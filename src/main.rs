//! Voice.exp — Paso 1: escuchar el micrófono y mostrar en la terminal lo que
//! dices, usando Whisper en local, y medir cuánto tarda (latencia).
//!
//! Cómo fluye el audio:
//!
//!   micrófono --(hilo de cpal)--> canal mpsc --> hilo principal
//!                                                  |
//!            remuestrear a 16 kHz --> juntar N segundos --> Whisper --> texto

mod audio;
mod transcriptor;

use std::error::Error;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use audio::FRECUENCIA_WHISPER;
use transcriptor::Transcriptor;

/// Opciones que se pueden pasar al ejecutar el programa.
struct Opciones {
    modelo: String,
    idioma: String,
    segundos: f32,
    ventana: f32,
    microfono: Option<String>,
    umbral: f32,
    listar: bool,
}

const AYUDA: &str = "\
Voice.exp — Paso 1: voz a texto en vivo con Whisper

Uso:
  cargo run --release -- [opciones]

Opciones:
  --modelo <ruta>       Modelo de Whisper   (por defecto: models/ggml-base.bin)
  --idioma <código>     es, en, ... o auto  (por defecto: es)
  --segundos <n>        Largo de cada pedazo de audio, de 1 a 10 (por defecto: 2)
  --ventana <n>         Segundos que analiza Whisper, mayor que --segundos y hasta 30
                        (por defecto: 30). Más chica = mucho más rápido; prueba 5.
  --microfono <texto>   Usa el micrófono cuyo nombre contenga <texto>
  --umbral <n>          Volumen mínimo para considerar que hablas (por defecto: 0.01)
  --listar              Muestra los micrófonos disponibles y sale
  --ayuda               Muestra esta ayuda
";

fn main() {
    if let Err(error) = ejecutar() {
        eprintln!("\nError: {error}");
        std::process::exit(1);
    }
}

fn ejecutar() -> Result<(), Box<dyn Error>> {
    let opciones = leer_opciones()?;

    if opciones.listar {
        return audio::listar_microfonos();
    }

    // --- 1. Cargar Whisper -------------------------------------------------
    println!("Cargando modelo {} ...", opciones.modelo);
    let inicio = Instant::now();
    let mut transcriptor = Transcriptor::nuevo(&opciones.modelo, &opciones.idioma, opciones.ventana)?;
    println!(
        "Modelo cargado en {:.2} s (idioma: {}, ventana: {} s, {} hilos de CPU)",
        inicio.elapsed().as_secs_f32(),
        opciones.idioma,
        opciones.ventana,
        transcriptor.hilos
    );

    // La primera pasada siempre es más lenta (reserva memoria). La hacemos
    // ahora con 1 s de silencio para que no ensucie las mediciones.
    let inicio = Instant::now();
    transcriptor.transcribir(&vec![0.0; FRECUENCIA_WHISPER as usize])?;
    println!("Pasada de calentamiento: {:.2} s", inicio.elapsed().as_secs_f32());

    // --- 2. Abrir el micrófono ---------------------------------------------
    // `mpsc` = "multiple producer, single consumer": un canal para pasar
    // datos de un hilo a otro. El micrófono envía (tx) y nosotros recibimos (rx).
    let (tx, rx) = mpsc::channel::<audio::Bloque>();
    let captura = audio::iniciar_captura(opciones.microfono.as_deref(), tx)?;
    println!("Micrófono: {} ({} Hz)", captura.nombre, captura.frecuencia);

    // --- 3. Enter para terminar ----------------------------------------------
    // Un hilo aparte espera a que presiones Enter y avisa con una bandera.
    let terminar = Arc::new(AtomicBool::new(false));
    {
        let terminar = Arc::clone(&terminar);
        std::thread::spawn(move || {
            let mut linea = String::new();
            let _ = io::stdin().read_line(&mut linea);
            terminar.store(true, Ordering::Relaxed);
        });
    }

    println!(
        "\nHabla con normalidad. Cada {} s verás lo que dijiste.\nPresiona Enter para terminar y ver el resumen.\n",
        opciones.segundos
    );

    // --- 4. Bucle principal ----------------------------------------------------
    let mut remuestreador = audio::Remuestreador::new(captura.frecuencia);
    let mut pendiente: Vec<f32> = Vec::new(); // audio a 16 kHz aún sin transcribir
    let muestras_por_pedazo = (opciones.segundos * FRECUENCIA_WHISPER as f32) as usize;
    let mut estadisticas = Estadisticas::default();

    while !terminar.load(Ordering::Relaxed) {
        // Esperamos audio nuevo, pero como máximo 100 ms, para revisar
        // seguido si presionaste Enter.
        let bloque = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(bloque) => bloque,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("El micrófono dejó de enviar audio".into());
            }
        };
        remuestreador.procesar(&bloque.muestras, &mut pendiente);

        // Cuando ya juntamos un pedazo completo, lo transcribimos.
        while pendiente.len() >= muestras_por_pedazo {
            let pedazo: Vec<f32> = pendiente.drain(..muestras_por_pedazo).collect();

            // Momento en que se grabó la última muestra de este pedazo: la
            // llegada del bloque, menos lo que sobró después del pedazo.
            let sobrante = Duration::from_secs_f32(pendiente.len() as f32 / FRECUENCIA_WHISPER as f32);
            let fin_del_pedazo = bloque.instante.checked_sub(sobrante).unwrap_or(bloque.instante);

            // Si casi no hay volumen, ni se lo pasamos a Whisper: con silencio
            // tiende a "inventar" frases (como "¡Gracias por ver!").
            let nivel = audio::nivel_rms(&pedazo);
            if nivel < opciones.umbral {
                print!("\r  (silencio · nivel {nivel:.3})          ");
                io::stdout().flush()?;
                continue;
            }

            let inicio = Instant::now();
            let texto = transcriptor.transcribir(&pedazo)?;
            let tiempo_whisper = inicio.elapsed();
            let latencia = fin_del_pedazo.elapsed();
            estadisticas.agregar(tiempo_whisper, latencia);

            let texto = if texto.is_empty() { "(no entendí nada)" } else { &texto };
            println!(
                "\r[whisper {:.2} s | latencia {:.2} s | nivel {:.3}]  {texto}",
                tiempo_whisper.as_secs_f32(),
                latencia.as_secs_f32(),
                nivel
            );
        }
    }

    estadisticas.imprimir(opciones.segundos);
    Ok(())
}

/// Lee las opciones de la línea de comandos (lo que va después de `--`).
fn leer_opciones() -> Result<Opciones, Box<dyn Error>> {
    let mut opciones = Opciones {
        modelo: "models/ggml-base.bin".to_string(),
        idioma: "es".to_string(),
        segundos: 2.0,
        ventana: 30.0,
        microfono: None,
        umbral: 0.01,
        listar: false,
    };

    let mut argumentos = std::env::args().skip(1); // el primero es el nombre del programa
    while let Some(argumento) = argumentos.next() {
        let mut valor = |nombre: &str| {
            argumentos
                .next()
                .ok_or_else(|| format!("Falta el valor después de {nombre}"))
        };
        match argumento.as_str() {
            "--modelo" => opciones.modelo = valor("--modelo")?,
            "--idioma" => opciones.idioma = valor("--idioma")?,
            "--microfono" => opciones.microfono = Some(valor("--microfono")?),
            "--segundos" => {
                opciones.segundos = valor("--segundos")?
                    .parse()
                    .map_err(|_| "--segundos necesita un número, por ejemplo 2 o 1.5")?;
            }
            "--ventana" => {
                opciones.ventana = valor("--ventana")?
                    .parse()
                    .map_err(|_| "--ventana necesita un número, por ejemplo 5")?;
            }
            "--umbral" => {
                opciones.umbral = valor("--umbral")?
                    .parse()
                    .map_err(|_| "--umbral necesita un número, por ejemplo 0.01")?;
            }
            "--listar" => opciones.listar = true,
            "-h" | "--ayuda" | "--help" => {
                print!("{AYUDA}");
                std::process::exit(0);
            }
            otro => return Err(format!("Opción desconocida: {otro}. Usa --ayuda para ver las opciones.").into()),
        }
    }

    if !(1.0..=10.0).contains(&opciones.segundos) {
        return Err("--segundos debe estar entre 1 y 10".into());
    }
    // Cada pedazo tiene que caber en la ventana que analiza Whisper.
    if opciones.ventana <= opciones.segundos || opciones.ventana > 30.0 {
        return Err(format!(
            "--ventana debe ser mayor que --segundos ({}) y como máximo 30",
            opciones.segundos
        )
        .into());
    }
    Ok(opciones)
}

/// Junta los tiempos medidos para mostrar un resumen al final.
#[derive(Default)]
struct Estadisticas {
    pedazos: u32,
    whisper_total: Duration,
    whisper_max: Duration,
    latencia_total: Duration,
    latencia_max: Duration,
}

impl Estadisticas {
    fn agregar(&mut self, whisper: Duration, latencia: Duration) {
        self.pedazos += 1;
        self.whisper_total += whisper;
        self.whisper_max = self.whisper_max.max(whisper);
        self.latencia_total += latencia;
        self.latencia_max = self.latencia_max.max(latencia);
    }

    fn imprimir(&self, segundos: f32) {
        println!("\n--- Resumen ---");
        if self.pedazos == 0 {
            println!("No se transcribió ningún pedazo con voz.");
            println!("Si hablaste y solo viste \"silencio\", prueba un --umbral más bajo (mira el nivel).");
            return;
        }
        let whisper_prom = self.whisper_total.as_secs_f32() / self.pedazos as f32;
        let latencia_prom = self.latencia_total.as_secs_f32() / self.pedazos as f32;
        println!("Pedazos con voz: {}", self.pedazos);
        println!(
            "Whisper:  promedio {whisper_prom:.2} s, máximo {:.2} s, por cada {segundos} s de audio",
            self.whisper_max.as_secs_f32()
        );
        println!(
            "          => {:.2}x tiempo real (menos de 1.0 = alcanza a seguirte)",
            whisper_prom / segundos
        );
        println!(
            "Latencia: promedio {latencia_prom:.2} s, máximo {:.2} s (desde que terminó el pedazo hasta ver el texto)",
            self.latencia_max.as_secs_f32()
        );
        println!(
            "Peor caso para una palabra dicha al inicio de un pedazo: ~{:.1} s",
            segundos + latencia_prom
        );
    }
}
