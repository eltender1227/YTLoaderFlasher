<div align="center">

<img src="icon.png" alt="YTLoader Flasher" width="96">

# YTLoader Flasher

**La versión ligera de [YTLoader](https://github.com/eltender1227/YTLoader), hecha en Rust para PCs de pocos recursos.**

[Página web](https://eltender1227.github.io/YTLoaderFlasher/) ·
[Descargar](https://github.com/eltender1227/YTLoaderFlasher/releases/latest) ·
[YTLoader original](https://github.com/eltender1227/YTLoader) ·
[Reportar un error](https://github.com/eltender1227/YTLoaderFlasher/issues/new)

</div>

---

Flasher copia la interfaz de YTLoader, pero está reescrito en Rust y pensado para computadoras viejas o lentas: un solo archivo, sin instalador, que pesa unos 33 MB y usa unos 25 MB de memoria con la ventana abierta (medidos en una PC con Windows 11).

> ¿Tienes una PC normal? [YTLoader](https://github.com/eltender1227/YTLoader) es el programa completo, con más funciones. Flasher es su hermano pequeño.

## Qué hace

- Descarga archivos directos en paralelo, con pausa, reanudar y cancelar.
- Lee las listas `.ytl` de YTLoader (menú Archivo, o doble clic con «Abrir con»).
- Bloquea sitios de contenido para adultos, igual que YTLoader.
- Convierte audio con un ffmpeg incluido: mp3, m4a, aac, flac, wav, ogg y opus.
- En video solo cambia el contenedor (mp4, mkv, mov), sin recodificar.
- YouTube y otros sitios (TikTok, SoundCloud, Twitch, X, Reddit…) con yt-dlp, que se descarga la primera vez que hace falta, verificado con su suma SHA-256.
- Temas claro, oscuro y YTLoader.

## Lo que todavía no hace

- Video de YouTube a 720p como máximo, sin pausa (solo cancelar). Una lista de reproducción baja solo el video del enlace.
- Algunos videos de YouTube piden un motor de JavaScript (deno) que Flasher no incluye.
- Sitios que piden iniciar sesión (como Vimeo): no maneja cookies.
- Solo probado en Windows 11. Windows 7, Linux y macOS no se han probado en equipos reales.
- En Linux y macOS (experimentales) no trae ffmpeg: hay que instalarlo aparte (`sudo apt install ffmpeg` o `brew install ffmpeg`).
- No está firmado: Windows puede mostrar un aviso de «editor desconocido».

## Cómo se usa

1. Descarga el `.exe` desde [Releases](https://github.com/eltender1227/YTLoaderFlasher/releases/latest) y ábrelo. No hay nada que instalar. Ahí también están las versiones experimentales para **Linux** (`.tar.gz`) y **macOS** (`.zip` con la app, Intel o Apple Silicon).
2. Pega un enlace, o abre una lista con *Archivo → Importar lista de descargas (.ytl)*.
3. Elige formato y calidad en el cuadro «Conversión».
4. Pulsa **Descargar selección**.

## Espacio en disco

El `.exe` de 32 bits lleva el ffmpeg comprimido dentro. La primera vez que conviertes audio lo descomprime en `%LOCALAPPDATA%\YTLoader Flasher` (unos 73 MB), y ahí guarda también yt-dlp (unos 18 MB). *Archivo → Liberar espacio* los borra; se vuelven a preparar cuando hagan falta.

## Compilar desde el código

Necesitas [Rust](https://rustup.rs) y las herramientas de compilación de Visual Studio (C++).

```
cargo build --release --target i686-pc-windows-msvc
```

La versión de 32 bits es la que incluye el ffmpeg (`src/ffmpeg32.xz`). Una compilación de 64 bits usa un `ffmpeg.exe` que esté junto al programa.

## Licencia

[MIT](LICENSE). yt-dlp y ffmpeg son proyectos independientes con sus propias licencias.
