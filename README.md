# Voice.exp

Presentador por voz escrito en Rust: avanza tus diapositivas (y animaciones
que se detienen por secciones) según lo que vas diciendo, sin tocar nada.
Todo corre en local.

> Estado: **Paso 1**. Escucha el micrófono y muestra en la terminal lo que dices
> (Whisper local), midiendo la latencia.

## Hoja de ruta

- [x] **Paso 0**: entorno (Rust + herramientas de C++) y proyecto.
- [x] **Paso 1**: micrófono (`cpal`) + voz a texto (`whisper-rs`) en la terminal, con medición de latencia.
- [ ] **Paso 2**: ventana con diapositivas que cambian con una tecla.
- [ ] **Paso 3**: avanzar por palabras clave.
- [ ] **Paso 4**: modo práctica + embeddings para avanzar por contexto.
- [ ] **Paso 5**: verificación de hablante (solo mi voz).
- [ ] **Paso 6**: modo preguntas (bloqueado).
- [ ] **Paso 7**: animaciones tipo video que se detienen por secciones.

## Requisitos (Windows)

1. **Rust**: <https://rustup.rs>
2. **Visual Studio Build Tools 2022** con "Desarrollo para el escritorio con C++"
   (trae el compilador MSVC, el Windows SDK y CMake).
3. **LLVM** (lo usa `whisper-rs` para generar el puente Rust ↔ C++):
   ```powershell
   winget install --id LLVM.LLVM
   ```
4. **Configuración de Cargo** en `%USERPROFILE%\.cargo\config.toml`:
   ```toml
   [env]
   # Solo si CMake no está en el PATH: usa el que trae Build Tools.
   CMAKE = "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\Common7\\IDE\\CommonExtensions\\Microsoft\\CMake\\CMake\\bin\\cmake.exe"

   # Importante: sin esto whisper.cpp compila SIN optimizar en Windows
   # (~10 veces más lento). El crate `cmake` pisa las opciones Release de
   # CMake con el generador de Visual Studio y se pierde /O2.
   CMAKE_C_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG"
   CMAKE_CXX_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG"
   ```

## Modelo de Whisper

Los modelos no están en el repo (pesan demasiado). Descarga el modelo `base`
multilingüe (~141 MB) en la carpeta `models/`:

```powershell
curl.exe -L -o models/ggml-base.bin https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin
```

## Uso

```powershell
cargo run --release
```

La primera compilación tarda varios minutos (compila whisper.cpp). Habla y
cada 2 segundos verás el texto con sus tiempos. Presiona **Enter** para
terminar y ver el resumen de latencia.

Opciones (van después de `--`):

| Opción | Qué hace | Por defecto |
| --- | --- | --- |
| `--modelo <ruta>` | Archivo del modelo de Whisper | `models/ggml-base.bin` |
| `--idioma <código>` | `es`, `en`, ... o `auto` | `es` |
| `--segundos <n>` | Largo de cada pedazo de audio (1 a 10) | `2` |
| `--ventana <n>` | Segundos que analiza Whisper (mayor que `--segundos`, hasta 30). Más chica = más rápido | `30` |
| `--microfono <texto>` | Usa el micrófono cuyo nombre contenga el texto | el predeterminado |
| `--umbral <n>` | Volumen mínimo para considerar que hablas | `0.01` |
| `--listar` | Lista los micrófonos y sale | |

Ejemplos:

```powershell
cargo run --release -- --listar
cargo run --release -- --idioma en --segundos 1.5
cargo run --release -- --microfono realtek
cargo run --release -- --ventana 5
```

## Latencia medida

Ryzen 5 PRO 5675U (6 núcleos, solo CPU), modelo `base`, pedazos de 2 s:

| Ventana | Whisper por pedazo |
| --- | --- |
| 30 s (normal) | ~1.0 s |
| 10 s | ~0.33 s |
| 5 s | ~0.18 s |

Medido con una voz sintética (TTS) limpia; con voz real y ruido de sala los
números pueden variar.

## Pruebas

```powershell
cargo test
```
