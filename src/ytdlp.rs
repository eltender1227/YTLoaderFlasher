//! yt-dlp para YouTube y demás sitios de video. No va dentro del programa (pesa unos 18 MB y se rompe cada pocas
//! semanas cuando un sitio cambia): se descarga la primera vez que hace falta desde el release oficial, se comprueba
//! su suma SHA-256 contra el archivo SHA2-256SUMS del mismo release y se guarda en la carpeta de datos de Flasher (%LOCALAPPDATA% en Windows).

use crate::motor::{Estado, Tarea};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

const BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";

/// Sitios que siempre se descargan con yt-dlp (en los demás se mira si el enlace es un archivo o una página).
const SITIOS: [&str; 12] = [
    "youtube.com", "youtu.be", "youtube-nocookie.com", "tiktok.com", "soundcloud.com", "twitch.tv",
    "dailymotion.com", "bandcamp.com", "twitter.com", "x.com", "reddit.com", "streamable.com",
];

pub fn es_sitio_de_video(url: &str) -> bool {
    let sin = url.split_once("://").map_or(url, |(_, r)| r);
    let host = sin.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host).split(':').next().unwrap_or(host).to_ascii_lowercase();
    SITIOS.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Archivo del release oficial de yt-dlp para este sistema.
fn asset() -> &'static str {
    if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_os = "linux") {
        if cfg!(target_arch = "aarch64") { "yt-dlp_linux_aarch64" } else { "yt-dlp_linux" }
    } else if cfg!(target_pointer_width = "32") {
        "yt-dlp_x86.exe"
    } else {
        "yt-dlp.exe"
    }
}

const NOMBRE: &str = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };

fn ruta() -> PathBuf {
    crate::ffmpeg::carpeta().join(NOMBRE)
}

/// Busca en una lista «suma  nombre» la suma del archivo `nombre`.
fn suma_de(sumas: &str, nombre: &str) -> Option<String> {
    sumas.lines().find_map(|l| {
        let mut p = l.split_whitespace();
        let (h, n) = (p.next()?, p.next()?);
        (n.trim_start_matches('*') == nombre && h.len() == 64).then(|| h.to_ascii_lowercase())
    })
}

pub fn ocupado() -> u64 {
    ruta().metadata().map(|m| m.len()).unwrap_or(0)
}

/// Borra yt-dlp: la próxima descarga de video baja la versión más reciente.
pub fn borrar() -> u64 {
    let n = ocupado();
    let _ = std::fs::remove_file(ruta());
    let _ = std::fs::remove_file(ruta().with_extension("part"));
    n
}

/// Ruta de un yt-dlp listo para usar; si hace falta lo descarga (con el avance en `t`).
pub fn asegurar(t: &Tarea) -> Result<PathBuf, String> {
    if let Ok(exe) = std::env::current_exe() {
        let junto = exe.with_file_name(NOMBRE);
        if junto.is_file() {
            return Ok(junto);
        }
    }
    let r = ruta();
    if r.metadata().map(|m| m.len() > 1_000_000).unwrap_or(false) {
        return Ok(r);
    }
    *t.estado.lock().unwrap() = Estado::Instalando;
    t.hecho.store(0, Relaxed);
    t.total.store(0, Relaxed);
    let agente = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(30)).build();
    let sumas = agente
        .get(&format!("{BASE}SHA2-256SUMS"))
        .call()
        .map_err(|e| format!("no se pudo descargar yt-dlp (¿hay internet?): {e}"))?
        .into_string()
        .map_err(|e| e.to_string())?;
    let esperada = suma_de(&sumas, asset()).ok_or("el release de yt-dlp no trae la suma de verificación")?;
    let resp = agente.get(&format!("{BASE}{}", asset())).call().map_err(|e| format!("no se pudo descargar yt-dlp: {e}"))?;
    if let Some(l) = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()) {
        t.total.store(l, Relaxed);
    }
    std::fs::create_dir_all(crate::ffmpeg::carpeta()).map_err(|e| e.to_string())?;
    let parcial = r.with_extension("part");
    let hecho = (|| -> Result<String, String> {
        let mut lector = resp.into_reader();
        let mut f = std::fs::File::create(&parcial).map_err(|e| e.to_string())?;
        let mut h = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        loop {
            if t.cancelar.load(Relaxed) {
                return Err("cancelada".into());
            }
            let n = lector.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            f.write_all(&buf[..n]).map_err(|e| format!("no se pudo guardar yt-dlp (¿falta espacio?): {e}"))?;
            t.hecho.fetch_add(n as u64, Relaxed);
        }
        Ok(format!("{:x}", h.finalize()))
    })();
    let suma = match hecho {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(&parcial);
            return Err(e);
        }
    };
    if suma != esperada {
        let _ = std::fs::remove_file(&parcial);
        return Err("yt-dlp descargado no coincide con su suma de verificación; se descartó".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&parcial, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&parcial, &r).map_err(|e| e.to_string())?;
    t.hecho.store(0, Relaxed);
    t.total.store(0, Relaxed);
    Ok(r)
}

/// Argumentos de yt-dlp según la pestaña (`audio`), el formato y la calidad elegidos.
pub fn argumentos(formato: &str, calidad: &str, audio: bool) -> Vec<String> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    if audio {
        if formato == crate::opciones::ORIGINAL {
            return s(&["-f", "ba/b"]);
        }
        let codec = if formato == "ogg" { "vorbis" } else { formato };
        let mut v = s(&["-x", "--audio-format", codec]);
        if !matches!(formato, "flac" | "wav") {
            let q = match calidad {
                "320 kbps" => "320K",
                "192 kbps" => "192K",
                "128 kbps" => "128K",
                _ => "0",
            };
            v.extend(s(&["--audio-quality", q]));
        }
        v
    } else {
        // 720p como tope y H.264/AAC de preferencia: se reproduce en PCs viejas y no las atasca
        let mut v = s(&["-S", "res:720,vcodec:h264,acodec:m4a"]);
        if matches!(formato, "mp4" | "mkv" | "mov") {
            v.extend(s(&["--remux-video", formato]));
        }
        v
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn sitios() {
        assert!(es_sitio_de_video("https://www.youtube.com/watch?v=abc"));
        assert!(es_sitio_de_video("https://youtu.be/abc"));
        assert!(es_sitio_de_video("HTTPS://Music.YouTube.com:443/x"));
        assert!(es_sitio_de_video("https://x.com/u/status/1"));
        assert!(!es_sitio_de_video("https://notyoutube.com/a.mp4"));
        assert!(!es_sitio_de_video("https://youtube.com.malo.org/a"));
        assert!(!es_sitio_de_video("https://ejemplo.org/?u=youtube.com"));
        assert!(!es_sitio_de_video("https://youtube.com@ejemplo.org/x"));
    }

    #[test]
    fn sumas() {
        let l = format!("{}  yt-dlp.exe\n{} *yt-dlp_x86.exe\nbasura\n", "a".repeat(64), "B".repeat(64));
        assert_eq!(suma_de(&l, "yt-dlp_x86.exe"), Some("b".repeat(64)));
        assert_eq!(suma_de(&l, "yt-dlp.exe"), Some("a".repeat(64)));
        assert_eq!(suma_de(&l, "otro.exe"), None);
    }

    #[test]
    fn argumentos_de_audio_y_video() {
        assert_eq!(argumentos("original", "Máxima", true), ["-f", "ba/b"]);
        assert_eq!(argumentos("mp3", "192 kbps", true), ["-x", "--audio-format", "mp3", "--audio-quality", "192K"]);
        assert_eq!(argumentos("ogg", "Máxima", true), ["-x", "--audio-format", "vorbis", "--audio-quality", "0"]);
        assert_eq!(argumentos("flac", "128 kbps", true), ["-x", "--audio-format", "flac"]);
        assert_eq!(argumentos("original", "", false), ["-S", "res:720,vcodec:h264,acodec:m4a"]);
        assert_eq!(argumentos("mkv", "", false), ["-S", "res:720,vcodec:h264,acodec:m4a", "--remux-video", "mkv"]);
    }
}
