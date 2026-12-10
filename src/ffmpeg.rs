//! ffmpeg incluido en Flasher: va comprimido con xz dentro del .exe (72,6 MB -> 22,5 MB) y se descomprime
//! una sola vez, la primera vez que hace falta convertir. Si hay un ffmpeg.exe junto a Flasher, se usa ese.

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

#[cfg(target_pointer_width = "32")]
static XZ: &[u8] = include_bytes!("ffmpeg32.xz");
#[cfg(not(target_pointer_width = "32"))]
static XZ: &[u8] = &[];

static CANDADO: Mutex<()> = Mutex::new(());

pub fn carpeta() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|_| {
            std::env::var("HOME").map(|h| {
                let h = PathBuf::from(h);
                if cfg!(target_os = "macos") { h.join("Library").join("Application Support") } else { h.join(".local").join("share") }
            })
        })
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("YTLoader Flasher")
}

fn ruta() -> PathBuf {
    carpeta().join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })
}

/// Devuelve la ruta de un ffmpeg listo para usar, descomprimiéndolo si hace falta.
pub fn asegurar() -> Result<PathBuf, String> {
    let _g = CANDADO.lock().unwrap_or_else(|e| e.into_inner());
    if let Ok(exe) = std::env::current_exe() {
        let junto = exe.with_file_name(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
        if junto.is_file() {
            return Ok(junto);
        }
    }
    let r = ruta();
    if r.metadata().map(|m| m.len() > 1_000_000).unwrap_or(false) {
        return Ok(r);
    }
    if XZ.is_empty() {
        if let Some(sistema) = del_sistema() {
            return Ok(sistema);
        }
        return Err(if cfg!(windows) {
            "esta versión no incluye ffmpeg: copia ffmpeg.exe junto a YTLoader Flasher".into()
        } else if cfg!(target_os = "macos") {
            "falta ffmpeg: instálalo con Homebrew (brew install ffmpeg)".into()
        } else {
            "falta ffmpeg: instálalo con el gestor de paquetes (por ejemplo, sudo apt install ffmpeg)".into()
        });
    }
    std::fs::create_dir_all(carpeta()).map_err(|e| format!("no se pudo crear la carpeta de ffmpeg: {e}"))?;
    let parcial = r.with_extension("part");
    let hecho = (|| -> io::Result<()> {
        let mut dec = liblzma::read::XzDecoder::new(XZ);
        let mut f = File::create(&parcial)?;
        io::copy(&mut dec, &mut f)?;
        Ok(())
    })();
    if let Err(e) = hecho {
        let _ = std::fs::remove_file(&parcial);
        return Err(format!("no se pudo descomprimir ffmpeg (¿falta espacio en disco?): {e}"));
    }
    std::fs::rename(&parcial, &r).map_err(|e| e.to_string())?;
    Ok(r)
}

/// En Linux y macOS se usa el ffmpeg instalado en el sistema. Se miran también las rutas de Homebrew, porque
/// una app abierta desde el Finder no recibe el PATH de la terminal.
fn del_sistema() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let candidatos = ["ffmpeg", "/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg", "/usr/bin/ffmpeg"];
    candidatos.iter().map(PathBuf::from).find(|p| {
        std::process::Command::new(p)
            .arg("-version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// Tamaño que ocupa ffmpeg descomprimido (0 si no lo está).
pub fn ocupado() -> u64 {
    ruta().metadata().map(|m| m.len()).unwrap_or(0)
}

/// Borra el ffmpeg descomprimido para recuperar espacio; se vuelve a descomprimir cuando haga falta.
pub fn liberar() -> u64 {
    let _g = CANDADO.lock().unwrap_or_else(|e| e.into_inner());
    let n = ocupado();
    let _ = std::fs::remove_file(ruta());
    let _ = std::fs::remove_file(ruta().with_extension("part"));
    n
}
