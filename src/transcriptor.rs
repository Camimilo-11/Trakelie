//! Voz a texto con Whisper (whisper.cpp, usado desde Rust con `whisper-rs`).
//!
//! Whisper recibe audio a 16 kHz mono (números f32 entre -1.0 y 1.0) y
//! devuelve el texto. Todo corre en tu CPU, sin internet.

use std::error::Error;
use std::path::Path;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};

use crate::audio::FRECUENCIA_WHISPER;

/// whisper.cpp ignora audios de menos de 1 segundo. Si llega algo más corto,
/// lo rellenamos con silencio hasta este largo (1.1 s).
const MUESTRAS_MINIMAS: usize = (FRECUENCIA_WHISPER as usize) * 11 / 10;

pub struct Transcriptor {
    /// Memoria de trabajo de Whisper. Guarda internamente una referencia al
    /// modelo cargado, así que no hace falta guardar el modelo aparte.
    estado: WhisperState,
    /// Código de idioma: "es", "en", ... o "auto" para que lo detecte solo.
    idioma: String,
    /// Cuántos hilos de CPU usa Whisper.
    pub hilos: i32,
    /// "audio_ctx" de whisper.cpp: cuánto audio mira el codificador, en
    /// unidades de 20 ms (1500 = 30 s). 0 = lo normal (30 s).
    audio_ctx: i32,
}

impl Transcriptor {
    /// Carga el modelo desde un archivo `.bin` (por ejemplo models/ggml-base.bin).
    ///
    /// `ventana_segundos`: cuánto audio analiza el codificador de Whisper.
    /// Lo normal son 30 s, aunque le pases 2 s (rellena el resto con silencio),
    /// y eso es lo que más tarda. Con una ventana más chica va mucho más
    /// rápido, pero puede perder algo de precisión. Debe ser mayor que el
    /// largo de cada pedazo de audio.
    pub fn nuevo(ruta_modelo: &str, idioma: &str, ventana_segundos: f32) -> Result<Self, Box<dyn Error>> {
        if !Path::new(ruta_modelo).exists() {
            return Err(format!(
                "No encuentro el modelo en \"{ruta_modelo}\". Descárgalo como dice el README."
            )
            .into());
        }

        // whisper.cpp imprime muchos mensajes técnicos; esto los silencia.
        whisper_rs::install_logging_hooks();

        let contexto =
            WhisperContext::new_with_params(ruta_modelo, WhisperContextParameters::default())?;
        let estado = contexto.create_state()?;

        // Tu Ryzen tiene 12 hilos lógicos (6 núcleos físicos). Whisper rinde
        // mejor con un hilo por núcleo físico, así que usamos la mitad.
        let logicos = std::thread::available_parallelism().map_or(4, |n| n.get());
        let hilos = (logicos / 2).clamp(1, 8) as i32;

        // Whisper divide el audio en "cuadros" de 20 ms: 50 por segundo.
        let audio_ctx = if ventana_segundos >= 30.0 {
            0
        } else {
            (ventana_segundos * 50.0).round() as i32
        };

        Ok(Self {
            estado,
            idioma: idioma.to_string(),
            hilos,
            audio_ctx,
        })
    }

    /// Convierte un pedazo de audio (16 kHz mono) en texto.
    pub fn transcribir(&mut self, audio: &[f32]) -> Result<String, Box<dyn Error>> {
        // Si el audio es muy corto, lo rellenamos con silencio al final.
        let mut relleno = Vec::new();
        let audio = if audio.len() < MUESTRAS_MINIMAS {
            relleno.extend_from_slice(audio);
            relleno.resize(MUESTRAS_MINIMAS, 0.0);
            &relleno[..]
        } else {
            audio
        };

        // Greedy = en cada paso elige la palabra más probable. Es lo más
        // rápido; "BeamSearch" es más preciso pero bastante más lento.
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_n_threads(self.hilos);
        params.set_language(Some(&self.idioma));
        params.set_translate(false); // transcribir, no traducir al inglés
        params.set_no_context(true); // cada pedazo es independiente del anterior
        params.set_single_segment(true); // pedazos cortos: un solo bloque de texto
        params.set_no_timestamps(true); // no necesitamos tiempos por palabra
        params.set_suppress_blank(true);
        params.set_suppress_nst(true); // ignora "ruidos" como [Música] o (aplausos)

        // Sin reintentos: si la primera pasada sale "dudosa", whisper.cpp por
        // defecto reintenta hasta 6 veces con más azar (temperatura). Con
        // silencio o ruido eso tardaba ~15 s. Una sola pasada = tiempo predecible.
        params.set_temperature_inc(0.0);

        // Tope de tokens (pedazos de palabra). Hablando rápido se dicen ~4
        // palabras por segundo, unos 6-8 tokens. Damos margen (10 por segundo,
        // más 10), y así Whisper no puede quedarse "enrollado" generando texto.
        let segundos_de_audio = audio.len() / FRECUENCIA_WHISPER as usize;
        params.set_max_tokens((segundos_de_audio * 10 + 10) as i32);

        params.set_audio_ctx(self.audio_ctx);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);

        self.estado.full(params, audio)?;

        // Whisper puede devolver varios "segmentos"; los unimos en un texto.
        let texto: String = self.estado.as_iter().map(|segmento| segmento.to_string()).collect();
        Ok(texto.trim().to_string())
    }
}
