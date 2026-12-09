//! Bloqueo de contenido para adultos. Siempre activo, igual que en YTLoader (no tiene interruptor).

const BASE: [&str; 6] = ["pornhub.com", "xvideos.com", "xnxx.com", "xhamster.com", "redtube.com", "youporn.com"];
const LISTA: &str = include_str!("bloqueo_dominios.txt");

fn host(url: &str) -> String {
    let resto = url.split("://").nth(1).unwrap_or(url);
    let autoridad = resto.split(['/', '?', '#']).next().unwrap_or("");
    let autoridad = autoridad.rsplit('@').next().unwrap_or("");
    let h = autoridad.split(':').next().unwrap_or("").to_lowercase();
    h.strip_prefix("www.").map(str::to_string).unwrap_or(h)
}

/// Devuelve el motivo del bloqueo, o None si se permite.
pub fn motivo(url: &str) -> Option<String> {
    let h = host(url);
    let extra = LISTA.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    for d in BASE.iter().copied().chain(extra) {
        let d = d.to_lowercase();
        if h == d || h.ends_with(&format!(".{d}")) {
            return Some(format!("Sitio bloqueado: {d}"));
        }
    }
    None
}
