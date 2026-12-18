//! Captura del micrófono con `cpal`.
//!
//! El micrófono entrega audio en su propio formato (por ejemplo 48 000
//! muestras por segundo y 2 canales). Whisper necesita 16 000 muestras por
//! segundo y 1 solo canal (mono). Este módulo:
//!   1. abre el micrófono,
//!   2. junta los canales en uno (mono),
//!   3. manda cada pedacito de audio al hilo principal por un canal (`mpsc`),
//!   4. y ofrece un `Remuestreador` para pasarlo a 16 kHz.

use std::error::Error;
use std::sync::mpsc::Sender;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

/// Frecuencia que espera Whisper: 16 000 muestras por segundo.
pub const FRECUENCIA_WHISPER: u32 = 16_000;

/// Un pedacito de audio recién capturado (ya en mono, pero todavía a la
/// frecuencia original del micrófono) y el momento en que llegó.
pub struct Bloque {
    pub muestras: Vec<f32>,
    pub instante: Instant,
}

/// Lo que devuelve `iniciar_captura`.
pub struct Captura {
    /// Mientras esta variable exista, el micrófono sigue grabando.
    /// Si se destruye (`drop`), la grabación se detiene.
    pub _stream: cpal::Stream,
    pub nombre: String,
    pub frecuencia: u32,
}

/// Nombre legible del dispositivo (por ejemplo "Micrófono (Realtek...)").
fn nombre_de(dispositivo: &cpal::Device) -> String {
    dispositivo
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "(sin nombre)".to_string())
}

/// Imprime los micrófonos disponibles. Útil para elegir uno con --microfono.
pub fn listar_microfonos() -> Result<(), Box<dyn Error>> {
    let host = cpal::default_host();
    let predeterminado = host.default_input_device().and_then(|d| d.id().ok());

    println!("Micrófonos disponibles:");
    for (i, dispositivo) in host.input_devices()?.enumerate() {
        let marca = if dispositivo.id().ok() == predeterminado {
            "  <- predeterminado"
        } else {
            ""
        };
        println!("  {}. {}{marca}", i + 1, nombre_de(&dispositivo));
    }
    Ok(())
}

/// Abre el micrófono y empieza a grabar. Cada bloque capturado se envía
/// por `enviar` hacia el hilo principal.
///
/// `filtro`: si viene, se usa el primer micrófono cuyo nombre lo contenga
/// (sin importar mayúsculas). Si no, el micrófono predeterminado de Windows.
pub fn iniciar_captura(
    filtro: Option<&str>,
    enviar: Sender<Bloque>,
) -> Result<Captura, Box<dyn Error>> {
    let host = cpal::default_host();

    let dispositivo = match filtro {
        Some(texto) => {
            let buscado = texto.to_lowercase();
            host.input_devices()?
                .find(|d| nombre_de(d).to_lowercase().contains(&buscado))
                .ok_or_else(|| {
                    format!("No encontré un micrófono que contenga \"{texto}\". Usa --listar para ver los nombres.")
                })?
        }
        None => host
            .default_input_device()
            .ok_or("Windows no tiene un micrófono predeterminado")?,
    };

    // La configuración "nativa" del micrófono: canales, frecuencia y formato.
    let config = dispositivo.default_input_config()?;
    let canales = config.channels() as usize;
    let frecuencia = config.sample_rate();

    // Cada micrófono puede entregar las muestras en un formato distinto
    // (números decimales f32, enteros i16, ...). Creamos el stream con el
    // tipo correcto y siempre lo convertimos a f32 entre -1.0 y 1.0.
    let stream = match config.sample_format() {
        SampleFormat::F32 => abrir::<f32>(&dispositivo, config.into(), canales, enviar)?,
        SampleFormat::I16 => abrir::<i16>(&dispositivo, config.into(), canales, enviar)?,
        SampleFormat::I32 => abrir::<i32>(&dispositivo, config.into(), canales, enviar)?,
        SampleFormat::U16 => abrir::<u16>(&dispositivo, config.into(), canales, enviar)?,
        otro => return Err(format!("Formato de audio no soportado: {otro}").into()),
    };
    stream.play()?;

    Ok(Captura {
        _stream: stream,
        nombre: nombre_de(&dispositivo),
        frecuencia,
    })
}

/// Crea el stream de entrada para un tipo de muestra `T` concreto.
///
/// La función que le pasamos a `build_input_stream` (el "callback") la llama
/// `cpal` desde su propio hilo cada ~10 ms con audio nuevo. Debe ser rápida:
/// solo convierte a mono y lo envía.
fn abrir<T>(
    dispositivo: &cpal::Device,
    config: cpal::StreamConfig,
    canales: usize,
    enviar: Sender<Bloque>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    dispositivo.build_input_stream::<T, _, _>(
        config,
        move |datos: &[T], _info| {
            // El audio viene "intercalado": [izq, der, izq, der, ...].
            // Cada grupo de `canales` muestras es un instante; lo promediamos.
            let mono: Vec<f32> = datos
                .chunks(canales)
                .map(|cuadro| {
                    cuadro.iter().map(|&m| f32::from_sample(m)).sum::<f32>() / canales as f32
                })
                .collect();
            // Si el hilo principal ya terminó, el envío falla: no pasa nada.
            let _ = enviar.send(Bloque {
                muestras: mono,
                instante: Instant::now(),
            });
        },
        |error| eprintln!("\nError en el micrófono: {error}"),
        None,
    )
}

/// Volumen promedio (RMS) de un pedazo de audio. ~0.0 es silencio total.
pub fn nivel_rms(audio: &[f32]) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    let suma: f32 = audio.iter().map(|m| m * m).sum();
    (suma / audio.len() as f32).sqrt()
}

/// Convierte audio de la frecuencia del micrófono a 16 kHz.
///
/// Usa interpolación lineal: cada muestra nueva cae "entre" dos muestras
/// originales, y tomamos el punto intermedio de la recta que las une.
/// Guarda estado entre llamadas porque el audio llega en bloques y no
/// queremos saltos en los bordes.
pub struct Remuestreador {
    /// Cuántas muestras originales avanzamos por cada muestra nueva
    /// (48 000 / 16 000 = 3.0).
    paso: f64,
    /// Posición (con decimales) de la próxima muestra a generar, contada
    /// desde el inicio del bloque actual. -1 significa "la última muestra
    /// del bloque anterior".
    posicion: f64,
    /// Última muestra del bloque anterior.
    anterior: f32,
}

impl Remuestreador {
    pub fn new(frecuencia_entrada: u32) -> Self {
        Self {
            paso: frecuencia_entrada as f64 / FRECUENCIA_WHISPER as f64,
            posicion: 0.0,
            anterior: 0.0,
        }
    }

    /// Remuestrea `entrada` y agrega el resultado al final de `salida`.
    pub fn procesar(&mut self, entrada: &[f32], salida: &mut Vec<f32>) {
        let Some(&ultima) = entrada.last() else {
            return;
        };
        let anterior = self.anterior;
        let muestra = |i: isize| if i < 0 { anterior } else { entrada[i as usize] };

        let n = entrada.len() as f64;
        while self.posicion < n - 1.0 {
            let i = self.posicion.floor();
            let fraccion = (self.posicion - i) as f32;
            let (a, b) = (muestra(i as isize), muestra(i as isize + 1));
            salida.push(a + (b - a) * fraccion);
            self.posicion += self.paso;
        }

        // Pasamos al siguiente bloque: las posiciones se "corren" n lugares.
        self.posicion -= n;
        self.anterior = ultima;
    }
}

// Pruebas automáticas: se corren con `cargo test`.
#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn de_48k_a_16k_queda_un_tercio_de_muestras() {
        let mut r = Remuestreador::new(48_000);
        let mut salida = Vec::new();
        // 1 segundo a 48 kHz, enviado en bloques de 480 (10 ms), como el micrófono.
        let entrada = vec![0.5_f32; 48_000];
        for bloque in entrada.chunks(480) {
            r.procesar(bloque, &mut salida);
        }
        assert!((salida.len() as i64 - 16_000).abs() <= 1, "salieron {}", salida.len());
        // Una señal constante debe seguir constante (salvo el primer valor,
        // que se mezcla con el "anterior" inicial de 0.0).
        assert!(salida[1..].iter().all(|&m| (m - 0.5).abs() < 1e-6));
    }

    #[test]
    fn de_44100_a_16k_tambien_funciona() {
        let mut r = Remuestreador::new(44_100);
        let mut salida = Vec::new();
        let entrada = vec![0.25_f32; 44_100];
        for bloque in entrada.chunks(441) {
            r.procesar(bloque, &mut salida);
        }
        assert!((salida.len() as i64 - 16_000).abs() <= 1, "salieron {}", salida.len());
    }

    #[test]
    fn nivel_de_silencio_es_cero() {
        assert_eq!(nivel_rms(&[0.0; 100]), 0.0);
        assert!((nivel_rms(&[0.5, -0.5, 0.5, -0.5]) - 0.5).abs() < 1e-6);
    }
}
