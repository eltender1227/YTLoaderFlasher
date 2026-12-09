//! Formatos y calidades que ofrece Flasher (subconjunto de los de YTLoader que ffmpeg 32 bits resuelve sin recodificar video).

pub const ORIGINAL: &str = "original";
pub const FORMATOS_AUDIO: [&str; 8] = ["original", "mp3", "m4a", "aac", "flac", "wav", "ogg", "opus"];
pub const FORMATOS_VIDEO: [&str; 4] = ["original", "mp4", "mkv", "mov"];
pub const CALIDADES_AUDIO: [&str; 4] = ["Máxima", "320 kbps", "192 kbps", "128 kbps"];

/// Tasa de bits para ffmpeg a partir de la etiqueta de calidad; None = «Máxima».
pub fn tasa(calidad: &str) -> Option<&'static str> {
    match calidad {
        "320 kbps" => Some("320k"),
        "192 kbps" => Some("192k"),
        "128 kbps" => Some("128k"),
        _ => None,
    }
}

/// Extensión y argumentos de ffmpeg para convertir a `formato`. None si no hay que convertir o no se soporta.
pub fn argumentos(formato: &str, calidad: &str) -> Option<(&'static str, Vec<String>)> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let con_tasa = |base: &[&str], maxima: &[&str]| {
        let mut v = s(base);
        match tasa(calidad) {
            Some(t) => v.extend(s(&["-b:a", t])),
            None => v.extend(s(maxima)),
        }
        v
    };
    Some(match formato {
        "mp3" => ("mp3", con_tasa(&["-vn", "-c:a", "libmp3lame"], &["-q:a", "0"])),
        "m4a" => ("m4a", con_tasa(&["-vn", "-c:a", "aac"], &["-b:a", "320k"])),
        "aac" => ("aac", {
            let mut v = con_tasa(&["-vn", "-c:a", "aac"], &["-b:a", "320k"]);
            v.extend(s(&["-f", "adts"]));
            v
        }),
        "flac" => ("flac", s(&["-vn", "-c:a", "flac"])),
        "wav" => ("wav", s(&["-vn", "-c:a", "pcm_s16le"])),
        "ogg" => ("ogg", con_tasa(&["-vn", "-c:a", "libvorbis"], &["-q:a", "10"])),
        "opus" => ("opus", con_tasa(&["-vn", "-c:a", "libopus"], &["-b:a", "256k"])),
        // Video: solo cambia el contenedor (sin recodificar), así una PC modesta no se atasca
        "mp4" => ("mp4", s(&["-c", "copy"])),
        "mkv" => ("mkv", s(&["-c", "copy"])),
        "mov" => ("mov", s(&["-c", "copy"])),
        _ => return None,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn todos_los_formatos_tienen_argumentos() {
        for f in FORMATOS_AUDIO.iter().chain(FORMATOS_VIDEO.iter()).filter(|f| **f != ORIGINAL) {
            for c in CALIDADES_AUDIO {
                assert!(argumentos(f, c).is_some(), "{f} {c}");
            }
        }
        assert!(argumentos("original", "Máxima").is_none());
        assert!(argumentos("exe", "Máxima").is_none());
    }

    #[test]
    fn calidad_mp3() {
        assert_eq!(argumentos("mp3", "192 kbps").unwrap().1, vec!["-vn", "-c:a", "libmp3lame", "-b:a", "192k"]);
        assert_eq!(argumentos("mp3", "Máxima").unwrap().1, vec!["-vn", "-c:a", "libmp3lame", "-q:a", "0"]);
        assert_eq!(argumentos("flac", "128 kbps").unwrap().1, vec!["-vn", "-c:a", "flac"]);
    }
}
