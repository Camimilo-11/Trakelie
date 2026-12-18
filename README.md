# Trakelie (Trackly)

Presentador por voz para Windows, escrito en Rust. La meta: que tus
diapositivas avancen solas según lo que vas diciendo. Todo corre en tu
computador, sin internet.

> **Estado actual (Paso 1):** el programa escucha el micrófono y escribe en la
> terminal lo que dices, usando Whisper en local, y mide cuánto tarda.
> Todavía no hay diapositivas.

---

## Qué hay en la carpeta

```
Trakelie/
├── src/
│   ├── main.rs          Programa principal: lee opciones, une las piezas, muestra el texto y el resumen
│   ├── audio.rs         Micrófono: lo abre, pasa el audio a mono y a 16 kHz (incluye pruebas)
│   └── transcriptor.rs  Whisper: carga el modelo y convierte audio en texto
├── models/              Aquí va el modelo de Whisper (no se sube a GitHub, cada quien lo descarga)
├── Cargo.toml           Nombre del proyecto y librerías que usa
├── Cargo.lock           Versiones exactas de esas librerías
└── target/              Lo que genera la compilación (no se sube a GitHub)
```

Librerías principales:

- [`cpal`](https://crates.io/crates/cpal): captura el micrófono.
- [`whisper-rs`](https://crates.io/crates/whisper-rs): usa
  [whisper.cpp](https://github.com/ggerganov/whisper.cpp) (voz a texto) desde Rust.

## Cómo funciona

```
micrófono ──► audio.rs ──► main.rs ──► transcriptor.rs ──► texto en la terminal
             (mono,        (junta       (Whisper en
              16 kHz)       pedazos      tu CPU)
                            de 2 s)
```

1. `audio.rs` abre el micrófono (el predeterminado de Windows, o el que elijas).
   El micrófono graba a su manera (por ejemplo 48 000 Hz y 2 canales); este
   archivo lo convierte a **1 canal y 16 000 Hz**, que es lo que pide Whisper.
2. `main.rs` junta el audio en **pedazos de 2 segundos**. Si un pedazo es casi
   silencio, lo salta (con silencio Whisper tiende a inventar frases).
3. `transcriptor.rs` le pasa cada pedazo a Whisper y devuelve el texto.
4. En la terminal ves el texto y dos tiempos: cuánto tardó Whisper y la
   latencia total. Al presionar **Enter** el programa termina y muestra un
   resumen.

## Lo que cada persona tiene que instalar (Windows)

Hazlo en este orden. Solo se hace una vez por computador.

### 1. Rust

Descárgalo de <https://rustup.rs> y sigue el instalador con las opciones por
defecto. Para comprobarlo, en una terminal nueva:

```powershell
cargo --version
```

### 2. Visual Studio Build Tools 2022

Descárgalo de <https://visualstudio.microsoft.com/es/downloads/> (sección
"Herramientas para Visual Studio" → "Build Tools para Visual Studio 2022").
En el instalador marca **"Desarrollo para el escritorio con C++"**. Eso trae el
compilador de C++, el Windows SDK y CMake, que hacen falta para compilar
whisper.cpp.

### 3. LLVM

`whisper-rs` lo usa para conectar Rust con el código de C++ de whisper.cpp:

```powershell
winget install --id LLVM.LLVM
```

Si al compilar sale un error que menciona `libclang`, cierra y vuelve a abrir
la terminal. Si sigue, agrega la variable de entorno
`LIBCLANG_PATH = C:\Program Files\LLVM\bin`.

### 4. Ajuste de Cargo (importante)

Crea o edita el archivo `%USERPROFILE%\.cargo\config.toml` (por ejemplo
`C:\Users\TU_USUARIO\.cargo\config.toml`) y pon esto:

```toml
[env]
# Ruta al CMake que trae Build Tools (Cargo no lo encuentra solo).
# Si ya tienes CMake en el PATH, puedes borrar esta línea.
CMAKE = "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\Common7\\IDE\\CommonExtensions\\Microsoft\\CMake\\CMake\\bin\\cmake.exe"

# Sin estas dos líneas whisper.cpp se compila SIN optimizar en Windows
# y queda unas 10 veces más lento (unos 13 s por pedazo en vez de menos de 1 s).
CMAKE_C_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG"
CMAKE_CXX_FLAGS_RELEASE = "/O2 /Ob2 /DNDEBUG"
```

Este archivo es de tu computador, no del repo: cada persona lo crea en el suyo.

### 5. Modelo de Whisper

El modelo no está en el repo porque pesa demasiado (~141 MB). Desde la carpeta
del proyecto, descarga el modelo `base` (sirve para español e inglés):

```powershell
curl.exe -L -o models/ggml-base.bin https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin
```

Al terminar debe existir el archivo `models/ggml-base.bin`.

## Cómo usarlo

Desde la carpeta del proyecto:

```powershell
cargo run --release
```

La primera vez tarda varios minutos porque compila whisper.cpp; después es
rápido. Habla con normalidad: cada 2 segundos verás lo que dijiste. Presiona
**Enter** para terminar.

Usa siempre `--release`: sin eso el programa es mucho más lento.

### Opciones

Van después de `--`, por ejemplo `cargo run --release -- --idioma en`.

| Opción | Qué hace | Por defecto |
| --- | --- | --- |
| `--modelo <ruta>` | Archivo del modelo de Whisper | `models/ggml-base.bin` |
| `--idioma <código>` | `es`, `en`, ... o `auto` | `es` |
| `--segundos <n>` | Largo de cada pedazo de audio (1 a 10) | `2` |
| `--ventana <n>` | Segundos que analiza Whisper (mayor que `--segundos`, hasta 30). Más chica = más rápido | `30` |
| `--microfono <texto>` | Usa el micrófono cuyo nombre contenga ese texto | el predeterminado |
| `--umbral <n>` | Volumen mínimo para considerar que hablas | `0.01` |
| `--listar` | Muestra los micrófonos disponibles y sale | |
| `--ayuda` | Muestra la ayuda | |

Ejemplos:

```powershell
cargo run --release -- --listar              # ver qué micrófonos hay
cargo run --release -- --microfono realtek   # elegir uno
cargo run --release -- --ventana 5           # mucho más rápido
cargo run --release -- --idioma en --segundos 1.5
```

### Problemas comunes

| Lo que ves | Qué hacer |
| --- | --- |
| `No encuentro el modelo en "models/ggml-base.bin"` | Falta el paso 5, o no estás en la carpeta del proyecto. |
| Solo aparece `(silencio · nivel ...)` aunque hables | Baja el umbral, por ejemplo `--umbral 0.005`, o elige otro micrófono. |
| Cada pedazo tarda más de 5 s | Falta el ajuste de Cargo (paso 4) o no usaste `--release`. Después de agregar el ajuste, borra la carpeta `target/` y vuelve a compilar. |
| Error de compilación con `cmake` | Revisa la ruta `CMAKE` del paso 4 o instala Build Tools (paso 2). |
| Error de compilación con `libclang` | Revisa el paso 3. |

## Rendimiento medido

Ryzen 5 PRO 5675U (6 núcleos, solo CPU), modelo `base`, pedazos de 2 s:

| `--ventana` | Tiempo de Whisper por pedazo |
| --- | --- |
| 30 (por defecto) | ~1.0 s |
| 10 | ~0.33 s |
| 5 | ~0.18 s |

Medido con una voz sintética limpia; con voz real y ruido puede variar.

## Pruebas

```powershell
cargo test
```

## Hoja de ruta

- [x] **Paso 0:** entorno (Rust y herramientas de C++) y proyecto.
- [x] **Paso 1:** micrófono + voz a texto en la terminal, midiendo la latencia.
- [ ] **Paso 2:** ventana con diapositivas que cambian con una tecla.
- [ ] **Paso 3:** avanzar por palabras clave.
- [ ] **Paso 4:** modo práctica y avance por contexto (embeddings).
- [ ] **Paso 5:** que solo responda a tu voz.
- [ ] **Paso 6:** modo preguntas.
- [ ] **Paso 7:** animaciones tipo video que se detienen por secciones.
