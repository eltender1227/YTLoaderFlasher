//! Listas de descargas de YTLoader (.ytl): un JSON de DATOS (nunca código) con el nombre de la lista,
//! el tipo (música o video) y una lista de {titulo, enlace}. Mismas reglas que YTLoader.

use crate::bloqueo;
use crate::opciones;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ELEMENTOS: usize = 2000;
const MAX_ENLACE: usize = 2048;
const RESERVADOS: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

pub struct Lista {
    pub nombre: String,
    pub tipo: String, // "music" o "video"
    pub formato: String, // "" si el archivo no trae uno que Flasher soporte
    pub calidad: String, // "" si no trae una válida
    pub elementos: Vec<(String, String)>, // (título, enlace)
    pub omitidos: usize,
    pub bloqueados: usize,
}

/// Nombre válido como carpeta de Windows: sin rutas, sin caracteres prohibidos, sin nombres reservados.
pub fn nombre_carpeta_seguro(texto: &str, por_defecto: &str) -> String {
    let limpio: String = texto.chars().filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)).collect();
    let limpio = limpio.split_whitespace().collect::<Vec<_>>().join(" ");
    let limpio: String = limpio.trim_matches(|c| c == ' ' || c == '.').chars().take(80).collect();
    let limpio = limpio.trim_matches(|c| c == ' ' || c == '.').to_string();
    let primero = limpio.split('.').next().unwrap_or("").to_lowercase();
    if limpio.is_empty() || RESERVADOS.contains(&primero.as_str()) {
        por_defecto.to_string()
    } else {
        limpio
    }
}

/// Devuelve el enlace limpio si es http/https con servidor y sin usuario@; si no, None.
pub fn enlace_valido(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.chars().count() > MAX_ENLACE || url.chars().any(|c| c.is_whitespace() || (c as u32) < 32) {
        return None;
    }
    let bajo = url.to_ascii_lowercase();
    let resto = if bajo.starts_with("https://") {
        &url[8..]
    } else if bajo.starts_with("http://") {
        &url[7..]
    } else {
        return None;
    };
    let autoridad = resto.split(['/', '?', '#']).next().unwrap_or("");
    if autoridad.is_empty() || autoridad.contains('@') {
        return None;
    }
    Some(url.to_string())
}

pub fn leer(ruta: &Path) -> Result<Lista, String> {
    if ruta.extension().map(|e| e.to_ascii_lowercase()) != Some("ytl".into()) {
        return Err("solo se admiten archivos .ytl".into());
    }
    let meta = std::fs::metadata(ruta).map_err(|e| e.to_string())?;
    if meta.len() > MAX_BYTES {
        return Err("el archivo es demasiado grande".into());
    }
    let bytes = std::fs::read(ruta).map_err(|e| e.to_string())?;
    let texto = String::from_utf8(bytes).map_err(|e| format!("archivo dañado o con formato incorrecto ({e})"))?;
    leer_texto(texto.trim_start_matches('\u{feff}'))
}

pub fn leer_texto(texto: &str) -> Result<Lista, String> {
    let datos: Value = serde_json::from_str(texto).map_err(|e| format!("archivo dañado o con formato incorrecto ({e})"))?;
    if datos.get("ytl").and_then(Value::as_u64) != Some(1) {
        return Err("no es una lista de YTLoader (falta «ytl»: 1)".into());
    }
    let tipo = datos.get("tipo").and_then(Value::as_str).unwrap_or("");
    if tipo != "music" && tipo != "video" {
        return Err("«tipo» debe ser «music» o «video»".into());
    }
    let crudos = match datos.get("elementos").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a,
        _ => return Err("la lista no tiene elementos".into()),
    };
    if crudos.len() > MAX_ELEMENTOS {
        return Err(format!("demasiados elementos (máximo {MAX_ELEMENTOS})"));
    }
    let (mut vistos, mut elementos, mut omitidos, mut bloqueados) = (HashSet::new(), Vec::new(), 0usize, 0usize);
    for el in crudos {
        let (url_cruda, titulo_crudo) = match el {
            Value::Object(o) => (o.get("enlace").and_then(Value::as_str), o.get("titulo").and_then(Value::as_str)),
            Value::String(s) => (Some(s.as_str()), None),
            _ => (None, None),
        };
        let url = match url_cruda.and_then(enlace_valido) {
            Some(u) if !vistos.contains(&u) => u,
            _ => {
                omitidos += 1;
                continue;
            }
        };
        vistos.insert(url.clone());
        if bloqueo::motivo(&url).is_some() {
            bloqueados += 1;
            continue;
        }
        let titulo: String = titulo_crudo.unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect();
        let titulo = titulo.trim();
        elementos.push((if titulo.is_empty() { url.clone() } else { titulo.to_string() }, url));
    }
    if elementos.is_empty() {
        return Err(if bloqueados > 0 {
            "todos los enlaces son de sitios bloqueados (contenido para adultos)".into()
        } else {
            "ningún enlace de la lista es válido (solo se admiten http:// y https://)".into()
        });
    }
    let nombre = nombre_carpeta_seguro(datos.get("nombre").and_then(Value::as_str).unwrap_or(""), "Lista importada");
    let formatos: &[&str] = if tipo == "music" { &opciones::FORMATOS_AUDIO } else { &opciones::FORMATOS_VIDEO };
    let pedido = |campo: &str| datos.get(campo).and_then(Value::as_str).unwrap_or("").to_string();
    let formato = if formatos.contains(&pedido("formato").as_str()) { pedido("formato") } else { String::new() };
    let calidad = if tipo == "music" && opciones::CALIDADES_AUDIO.contains(&pedido("calidad").as_str()) { pedido("calidad") } else { String::new() };
    Ok(Lista { nombre, tipo: tipo.to_string(), formato, calidad, elementos, omitidos, bloqueados })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn lista(json: &str) -> Result<Lista, String> {
        leer_texto(json)
    }

    #[test]
    fn lista_valida() {
        let l = lista(r#"{"ytl":1,"nombre":"Mi lista","tipo":"music","elementos":[{"titulo":"A","enlace":"https://a.com/x.mp3"},{"titulo":"B","enlace":"http://b.org/y"}]}"#).unwrap();
        assert_eq!(l.nombre, "Mi lista");
        assert_eq!(l.tipo, "music");
        assert_eq!(l.elementos.len(), 2);
        assert_eq!(l.elementos[0], ("A".to_string(), "https://a.com/x.mp3".to_string()));
    }

    #[test]
    fn version_mal() {
        assert!(lista(r#"{"ytl":2,"tipo":"music","elementos":["http://a.com"]}"#).is_err());
        assert!(lista(r#"{"ytl":true,"tipo":"music","elementos":["http://a.com"]}"#).is_err());
        assert!(lista(r#"{"tipo":"music","elementos":["http://a.com"]}"#).is_err());
    }

    #[test]
    fn tipo_y_elementos() {
        assert!(lista(r#"{"ytl":1,"tipo":"otro","elementos":["http://a.com"]}"#).is_err());
        assert!(lista(r#"{"ytl":1,"tipo":"video","elementos":[]}"#).is_err());
        assert!(lista(r#"{"ytl":1,"tipo":"video"}"#).is_err());
        assert!(lista("no es json").is_err());
    }

    #[test]
    fn filtra_enlaces_malos_y_repetidos() {
        let l = lista(r#"{"ytl":1,"tipo":"video","elementos":[
            "http://ok.com/a","http://ok.com/a","ftp://x.com/a","javascript:alert(1)","http://usuario@x.com/a",
            "http://con espacio.com/a","","http://","https://bien.org/v",{"titulo":"T","enlace":"https://c.net/z"},5,null]}"#).unwrap();
        let urls: Vec<_> = l.elementos.iter().map(|e| e.1.as_str()).collect();
        assert_eq!(urls, vec!["http://ok.com/a", "https://bien.org/v", "https://c.net/z"]);
        assert_eq!(l.omitidos, 9);
    }

    #[test]
    fn bloquea_adultos() {
        let l = lista(r#"{"ytl":1,"tipo":"video","elementos":["https://www.pornhub.com/v","https://sub.xvideos.com/a","https://ok.com/a"]}"#).unwrap();
        assert_eq!(l.elementos.len(), 1);
        assert_eq!(l.bloqueados, 2);
        assert!(lista(r#"{"ytl":1,"tipo":"video","elementos":["https://xnxx.com/a"]}"#).is_err());
        assert!(bloqueo::motivo("https://notpornhub.com/a").is_none(), "un dominio parecido no debe bloquearse");
    }

    #[test]
    fn nombres_seguros() {
        assert_eq!(nombre_carpeta_seguro("..\\..\\Windows", "x"), "Windows");
        assert_eq!(nombre_carpeta_seguro("CON", "Lista"), "Lista");
        assert_eq!(nombre_carpeta_seguro("nul.txt", "Lista"), "Lista");
        assert_eq!(nombre_carpeta_seguro("  a<b>c:d  ", "x"), "abcd");
        assert_eq!(nombre_carpeta_seguro("", "Lista"), "Lista");
        assert_eq!(nombre_carpeta_seguro(&"x".repeat(200), "L").chars().count(), 80);
    }

    #[test]
    fn limites() {
        let muchos = format!(r#"{{"ytl":1,"tipo":"music","elementos":[{}]}}"#, (0..2001).map(|i| format!("\"http://a.com/{i}\"")).collect::<Vec<_>>().join(","));
        assert!(lista(&muchos).is_err());
        let largo = format!("http://a.com/{}", "x".repeat(2100));
        assert!(enlace_valido(&largo).is_none());
    }

    #[test]
    fn formato_y_calidad() {
        let l = lista(r#"{"ytl":1,"tipo":"music","formato":"mp3","calidad":"192 kbps","elementos":["http://a.com/x"]}"#).unwrap();
        assert_eq!((l.formato.as_str(), l.calidad.as_str()), ("mp3", "192 kbps"));
        let l = lista(r#"{"ytl":1,"tipo":"music","formato":"wma","calidad":"192K","elementos":["http://a.com/x"]}"#).unwrap();
        assert_eq!((l.formato.as_str(), l.calidad.as_str()), ("", ""), "formato no soportado y calidad inválida se ignoran");
        let l = lista(r#"{"ytl":1,"tipo":"video","formato":"mp3","calidad":"1080p","elementos":["http://a.com/x"]}"#).unwrap();
        assert_eq!(l.formato, "", "un formato de audio no vale en una lista de video");
    }

    #[test]
    fn bom_y_titulo_vacio() {
        let l = leer_texto("{\"ytl\":1,\"nombre\":\"\",\"tipo\":\"music\",\"elementos\":[{\"enlace\":\"http://a.com/x\"}]}").unwrap();
        assert_eq!(l.nombre, "Lista importada");
        assert_eq!(l.elementos[0].0, "http://a.com/x");
    }
}
