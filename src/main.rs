//! YTLoader Flasher: descargador ligero para PCs modestas. Interfaz Slint (renderizado por software)
//! con la misma estructura y paleta que YTLoader.
#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

mod bloqueo;
mod ffmpeg;
mod motor;
mod opciones;
mod ytdlp;
mod ytl;

use motor::{Estado, Tarea};
use slint::{Color, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};

slint::include_modules!();

const HILOS: usize = 4;

struct Seg {
    tarea: Arc<Tarea>,
    t: Instant,
    bytes: u64,
    vel: f64,
    sel: bool,
}

struct Pest {
    lista: Vec<Seg>,
    modelo: Rc<VecModel<Fila>>,
}

type Estado_ = Rc<RefCell<Vec<Pest>>>;

fn perfil() -> String {
    std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into())
}

fn carpeta_oficial(tab: i32) -> String {
    let sub = if tab == 0 { "Music" } else { "Videos" };
    Path::new(&perfil()).join(sub).to_string_lossy().into_owned()
}

fn tam(n: f64) -> String {
    if n >= 1073741824.0 {
        format!("{:.2} GB", n / 1073741824.0)
    } else if n >= 1048576.0 {
        format!("{:.1} MB", n / 1048576.0)
    } else {
        format!("{:.0} KB", n / 1024.0)
    }
}

fn sitio(url: &str) -> String {
    url.split("://").nth(1).unwrap_or(url).split(['/', '?', ':']).next().unwrap_or("").to_string()
}

fn abrir_carpeta(ruta: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer.exe").arg(ruta).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(ruta).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(ruta).spawn();
}

// Paletas de YTLoader (mismo orden que los campos de `Tema`):
// bg, surface, surface_alt, fg, fg_muted, border, button_bg, button_fg, button_hover, button_active,
// accent, accent_fg, entry_bg, entry_fg, select_bg, select_fg, ok, error, info
const LIGHT: [&str; 19] = [
    "f0f0f0", "ffffff", "e8e8e8", "1b1b1b", "555a60", "c8c8c8", "e1e1e1", "1b1b1b", "d4d4d4", "c6c6c6",
    "0a7a5e", "ffffff", "ffffff", "1b1b1b", "cce4f7", "000000", "1a7f37", "c62828", "0b5cad",
];
const DARK: [&str; 19] = [
    "1e1e1e", "252526", "2d2d30", "e6e6e6", "a0a4ab", "3c3c3c", "333337", "f0f0f0", "3e3e42", "4a4a4f",
    "2bd4a5", "0b1220", "2b2b2b", "f0f0f0", "264f78", "ffffff", "4ec27a", "f47067", "58a6ff",
];
const YTLOADER: [&str; 19] = [
    "3F48CC", "2E36A8", "1A1F6B", "FFF200", "C9CDF5", "1A1F6B", "FFF200", "1A1F6B", "FFF866", "E6DA00",
    "FFF200", "1A1F6B", "2A31A0", "FFF200", "FFF200", "1A1F6B", "7CFC8A", "FF8A80", "9BD4FF",
];

fn color(h: &str) -> Color {
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(0);
    Color::from_rgb_u8(v(0), v(2), v(4))
}

fn aplicar_tema(w: &Ventana, nombre: &str) {
    let p = match nombre {
        "dark" => DARK,
        "ytloader" => YTLOADER,
        _ => LIGHT,
    };
    let t = w.global::<Tema>();
    t.set_bg(color(p[0]));
    t.set_surface(color(p[1]));
    t.set_surface_alt(color(p[2]));
    t.set_fg(color(p[3]));
    t.set_fg_muted(color(p[4]));
    t.set_border(color(p[5]));
    t.set_button_bg(color(p[6]));
    t.set_button_fg(color(p[7]));
    t.set_button_hover(color(p[8]));
    t.set_button_active(color(p[9]));
    t.set_accent(color(p[10]));
    t.set_accent_fg(color(p[11]));
    t.set_entry_bg(color(p[12]));
    t.set_entry_fg(color(p[13]));
    t.set_select_bg(color(p[14]));
    t.set_select_fg(color(p[15]));
    t.set_ok(color(p[16]));
    t.set_error(color(p[17]));
    t.set_info(color(p[18]));
}

/// Archivo → Importar lista (.ytl): agrega los enlaces como una carpeta nueva, lista para descargar.
fn importar_lista(ruta: &Path, w: &Ventana, pest: &Estado_, decir: &dyn Fn(&str)) {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
    let aviso = |nivel: MessageLevel, texto: String| {
        MessageDialog::new().set_title("YTLoader Flasher").set_level(nivel).set_description(texto).show();
    };
    let lista = match ytl::leer(ruta) {
        Ok(l) => l,
        Err(e) => return aviso(MessageLevel::Error, format!("Esa lista no es válida:\n{e}")),
    };
    let tab = if lista.tipo == "music" { 0usize } else { 1 };
    let ya: std::collections::HashSet<String> = pest.borrow()[tab].lista.iter().map(|s| s.tarea.url.clone()).collect();
    let nuevos: Vec<&(String, String)> = lista.elementos.iter().filter(|(_, u)| !ya.contains(u)).collect();
    let repetidos = lista.elementos.len() - nuevos.len();
    if nuevos.is_empty() {
        return aviso(MessageLevel::Info, "No se importó nada: todos los enlaces ya estaban en la cola.".into());
    }
    let mut texto = format!(
        "Lista «{}» ({})\n\n{} enlace(s) nuevo(s)",
        lista.nombre,
        if tab == 0 { "música" } else { "videos" },
        nuevos.len()
    );
    if lista.bloqueados > 0 {
        texto += &format!("\n{} bloqueado(s) por contenido para adultos", lista.bloqueados);
    }
    if repetidos > 0 {
        texto += &format!("\n{repetidos} ya estaban en la cola");
    }
    texto += "\n\nSolo importa listas de personas de confianza. ¿Agregarla a la cola?";
    let ok = MessageDialog::new()
        .set_title("YTLoader Flasher")
        .set_level(MessageLevel::Warning)
        .set_buttons(MessageButtons::YesNo)
        .set_description(texto)
        .show();
    if ok != MessageDialogResult::Yes {
        return;
    }
    let base = if tab == 0 { w.get_carpeta_musica() } else { w.get_carpeta_video() };
    let carpeta = Path::new(base.as_str()).join(&lista.nombre).to_string_lossy().into_owned();
    // El formato y la calidad vienen de la lista; si no traen uno válido, los de la pestaña
    let formato = if !lista.formato.is_empty() { lista.formato.clone() } else if tab == 0 { w.get_formato_musica().to_string() } else { w.get_formato_video().to_string() };
    let calidad = if tab != 0 { String::new() } else if !lista.calidad.is_empty() { lista.calidad.clone() } else { w.get_calidad_musica().to_string() };
    let mut tareas = Vec::with_capacity(nuevos.len());
    let mut p = pest.borrow_mut();
    for (titulo, url) in nuevos {
        let t = Tarea::con_opciones(url, &carpeta, titulo, &formato, &calidad);
        tareas.push(t.clone());
        p[tab].lista.push(Seg { tarea: t, t: Instant::now(), bytes: 0, vel: 0.0, sel: true });
    }
    drop(p);
    motor::consultar_lote(tareas);
    w.set_pestana(tab as i32);
    decir(&format!("Lista «{}» importada: {} enlace(s). Pulsa «Descargar selección».", lista.nombre, lista.elementos.len() - repetidos));
}

/// Modo de revisión (no lo usa el usuario): `--probar-ffmpeg <archivo> <formato> <calidad>` convierte una COPIA
/// del archivo y escribe el resultado en %TEMP%\flasher_prueba.txt.
fn probar_ffmpeg(entrada: &str, formato: &str, calidad: &str) {
    let dir = std::env::temp_dir().join("flasher_prueba");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let nombre = Path::new(entrada).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let t = Tarea::con_opciones(&format!("http://prueba.local/{nombre}"), &dir.to_string_lossy(), "", formato, calidad);
    let mut s = format!("copia: {:?}\n", std::fs::copy(entrada, &t.destino).map(|n| n));
    let ini = Instant::now();
    let r = motor::convertir(&t);
    s += &format!("resultado: {r:?}  ({:.1} s)\nffmpeg descomprimido: {} bytes\n", ini.elapsed().as_secs_f64(), ffmpeg::ocupado());
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            s += &format!("  en la carpeta: {} ({} bytes)\n", e.file_name().to_string_lossy(), e.metadata().map(|m| m.len()).unwrap_or(0));
        }
    }
    let _ = std::fs::write(std::env::temp_dir().join("flasher_prueba.txt"), s);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 5 && args[1] == "--probar-ffmpeg" {
        return probar_ffmpeg(&args[2], &args[3], &args[4]);
    }
    if args.len() >= 6 && args[1] == "--probar-ytdlp" {
        // --probar-ytdlp <url> <formato> <calidad o "-" para video> <carpeta>: descarga de verdad y escribe %TEMP%\flasher_prueba_yt.txt
        let calidad = if args[4] == "-" { "" } else { args[4].as_str() };
        let t = Tarea::con_opciones(&args[2], &args[5], "", &args[3], calidad);
        motor::consultar(t.clone());
        let ini = Instant::now();
        motor::ejecutar(t.clone(), HILOS);
        let mut s = format!("estado: {}\ntítulo: {}\nyt-dlp usado: {}\n({:.1} s)\n", t.estado().texto(), t.titulo_actual(), t.ytdlp.load(Relaxed), ini.elapsed().as_secs_f64());
        s += &format!("yt-dlp descargado: {} bytes\n", ytdlp::ocupado());
        if let Ok(rd) = std::fs::read_dir(&args[5]) {
            for e in rd.flatten() {
                s += &format!("  en la carpeta: {} ({} bytes)\n", e.file_name().to_string_lossy(), e.metadata().map(|m| m.len()).unwrap_or(0));
            }
        }
        let _ = std::fs::write(std::env::temp_dir().join("flasher_prueba_yt.txt"), s);
        return;
    }
    let ventana = Ventana::new().expect("no se pudo crear la ventana");
    let modelo_texto = |v: &[&str]| ModelRc::from(Rc::new(VecModel::from(v.iter().map(|s| SharedString::from(*s)).collect::<Vec<_>>())));
    ventana.set_formatos_audio(modelo_texto(&opciones::FORMATOS_AUDIO));
    ventana.set_formatos_video(modelo_texto(&opciones::FORMATOS_VIDEO));
    ventana.set_calidades_audio(modelo_texto(&opciones::CALIDADES_AUDIO));
    aplicar_tema(&ventana, "light");
    ventana.set_carpeta_musica(carpeta_oficial(0).into());
    ventana.set_carpeta_video(carpeta_oficial(1).into());

    let modelos = [Rc::new(VecModel::<Fila>::default()), Rc::new(VecModel::<Fila>::default())];
    ventana.set_filas_musica(ModelRc::from(modelos[0].clone()));
    ventana.set_filas_video(ModelRc::from(modelos[1].clone()));
    let pest: Estado_ = Rc::new(RefCell::new(vec![
        Pest { lista: Vec::new(), modelo: modelos[0].clone() },
        Pest { lista: Vec::new(), modelo: modelos[1].clone() },
    ]));
    let mensaje: Rc<RefCell<Option<(String, Instant)>>> = Rc::new(RefCell::new(None));
    let decir = {
        let m = mensaje.clone();
        move |t: &str| *m.borrow_mut() = Some((t.to_string(), Instant::now()))
    };

    {
        let (pest, decir) = (pest.clone(), decir.clone());
        ventana.on_anadir(move |tab, url, carpeta, formato, calidad| {
            let url = url.trim().to_string();
            let carpeta = carpeta.trim().to_string();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return "El enlace debe empezar por http:// o https://".into();
            }
            if carpeta.is_empty() {
                return "Elige una carpeta de destino.".into();
            }
            if let Some(m) = bloqueo::motivo(&url) {
                return m.into();
            }
            let tarea = Tarea::con_opciones(&url, &carpeta, "", &formato, if tab == 0 { &calidad } else { "" });
            let hilo = tarea.clone();
            std::thread::spawn(move || motor::consultar(hilo));
            pest.borrow_mut()[tab as usize].lista.push(Seg { tarea, t: Instant::now(), bytes: 0, vel: 0.0, sel: true });
            decir("Enlace agregado.");
            SharedString::new()
        });
    }
    ventana.on_pegar(|| {
        arboard::Clipboard::new().and_then(|mut c| c.get_text()).map(|t| t.trim().to_string()).unwrap_or_default().into()
    });
    ventana.on_examinar(|actual| {
        let mut d = rfd::FileDialog::new().set_title("Elige la carpeta de destino");
        if Path::new(actual.as_str()).is_dir() {
            d = d.set_directory(actual.as_str());
        }
        d.pick_folder().map(|p| p.to_string_lossy().into_owned().into()).unwrap_or(actual)
    });
    ventana.on_carpeta_oficial(|tab| carpeta_oficial(tab).into());
    {
        let pest = pest.clone();
        ventana.on_alternar(move |tab, i| {
            if let Some(s) = pest.borrow_mut()[tab as usize].lista.get_mut(i as usize) {
                s.sel = !s.sel;
            }
        });
    }
    {
        let pest = pest.clone();
        ventana.on_sel_todo(move |tab| {
            let mut p = pest.borrow_mut();
            let l = &mut p[tab as usize].lista;
            let todas = l.iter().all(|s| s.sel);
            l.iter_mut().for_each(|s| s.sel = !todas);
        });
    }
    {
        let pest = pest.clone();
        ventana.on_quitar_sel(move |tab| {
            let mut p = pest.borrow_mut();
            p[tab as usize].lista.retain(|s| {
                if s.sel {
                    s.tarea.cancelar.store(true, Relaxed); // si estaba descargando, se detiene y se borra el parcial
                }
                !s.sel
            });
        });
    }
    {
        let pest = pest.clone();
        ventana.on_quitar_completados(move |tab| {
            pest.borrow_mut()[tab as usize].lista.retain(|s| s.tarea.estado() != Estado::Completada);
        });
    }
    {
        let (pest, decir) = (pest.clone(), decir.clone());
        ventana.on_descargar_sel(move |tab| {
            let mut n = 0;
            for s in pest.borrow().get(tab as usize).map(|p| p.lista.iter()).into_iter().flatten() {
                if s.sel && s.tarea.estado() == Estado::EnEspera {
                    let t = s.tarea.clone();
                    std::thread::spawn(move || motor::ejecutar(t, HILOS));
                    n += 1;
                }
            }
            decir(&if n == 0 { "No hay descargas «En espera» marcadas.".to_string() } else { format!("Iniciadas {n} descargas.") });
        });
    }
    {
        let (pest, w, decir) = (pest.clone(), ventana.as_weak(), decir.clone());
        ventana.on_menu_accion(move |accion| {
            let w = w.unwrap();
            let todas = |f: &dyn Fn(&Tarea)| {
                for p in pest.borrow().iter() {
                    for s in &p.lista {
                        if !s.tarea.estado().terminada() {
                            f(&s.tarea);
                        }
                    }
                }
            };
            match accion.as_str() {
                "importar" => {
                    if let Some(r) = rfd::FileDialog::new().set_title("Elige una lista de YTLoader").add_filter("Lista de YTLoader", &["ytl"]).pick_file() {
                        importar_lista(&r, &w, &pest, &decir);
                    }
                }
                "liberar" => {
                    let n = ffmpeg::liberar() + ytdlp::borrar();
                    decir(&if n > 0 { format!("Espacio liberado: {:.0} MB. ffmpeg y yt-dlp se vuelven a preparar cuando hagan falta.", n as f64 / 1048576.0) } else { "No había nada que liberar.".to_string() });
                }
                "actualizar" => {
                    let n = ytdlp::borrar();
                    decir(&if n > 0 { "yt-dlp se volverá a descargar (última versión) en el próximo video.".to_string() } else { "yt-dlp aún no estaba descargado: se bajará la última versión al usarlo.".to_string() });
                }
                "abrir" => abrir_carpeta(&(if w.get_pestana() == 0 { w.get_carpeta_musica() } else { w.get_carpeta_video() }).to_string()),
                "pausar" => todas(&|t| t.pausa.store(true, Relaxed)),
                "reanudar" => todas(&|t| t.pausa.store(false, Relaxed)),
                "cancelar" => todas(&|t| t.cancelar.store(true, Relaxed)),
                "salir" => {
                    let _ = slint::quit_event_loop();
                }
                "acerca" => {
                    rfd::MessageDialog::new()
                        .set_title("Acerca de YTLoader Flasher")
                        .set_description("YTLoader Flasher 0.1 (prototipo)\nDescargador ligero en Rust para PCs modestas.\nMismo estilo que YTLoader.")
                        .show();
                }
                a if a.starts_with("tema-") => aplicar_tema(&w, &a[5..]),
                _ => {}
            }
        });
    }

    // Doble clic en un .ytl (o «Abrir con» YTLoader Flasher): se importa al iniciar
    if let Some(a) = std::env::args().nth(1).filter(|a| a.to_lowercase().ends_with(".ytl")) {
        importar_lista(Path::new(&a), &ventana, &pest, &decir);
    }

    // Refresco cada 250 ms: la interfaz solo se redibuja cuando algo cambia
    let temporizador = Timer::default();
    {
        let (pest, w) = (pest.clone(), ventana.as_weak());
        temporizador.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let (mut curso, mut espera, mut vel_total) = (0, 0, 0.0);
            for p in pest.borrow_mut().iter_mut() {
                let mut filas = Vec::with_capacity(p.lista.len());
                for s in p.lista.iter_mut() {
                    let estado = s.tarea.estado();
                    let hecho = s.tarea.hecho.load(Relaxed);
                    let total = s.tarea.total.load(Relaxed);
                    let ahora = Instant::now();
                    let dt = ahora.duration_since(s.t).as_secs_f64();
                    if dt >= 0.5 {
                        let inst = hecho.saturating_sub(s.bytes) as f64 / dt;
                        s.vel = if s.vel == 0.0 { inst } else { 0.7 * s.vel + 0.3 * inst };
                        s.t = ahora;
                        s.bytes = hecho;
                    }
                    if estado != Estado::Descargando {
                        s.vel = 0.0;
                    }
                    match estado {
                        Estado::Descargando | Estado::Convirtiendo | Estado::Pausada | Estado::Preparando | Estado::Instalando => {
                            curso += 1;
                            vel_total += s.vel;
                        }
                        Estado::EnEspera => espera += 1,
                        _ => {}
                    }
                    let progreso = if estado == Estado::Completada { 1.0 } else if total > 0 { (hecho as f64 / total as f64) as f32 } else { 0.0 };
                    let texto = match &estado {
                        Estado::Descargando if total > 0 => format!("Descargando {:.0}%", progreso * 100.0),
                        e => e.texto(),
                    };
                    let tipo = match &estado {
                        Estado::Completada => 1,
                        Estado::Error(_) | Estado::Cancelada => 2,
                        Estado::Descargando | Estado::Convirtiendo | Estado::Pausada | Estado::Preparando | Estado::Instalando => 3,
                        Estado::EnEspera => 0,
                    };
                    let carpeta = Path::new(&s.tarea.destino).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    filas.push(Fila {
                        nombre: s.tarea.titulo_actual().into(),
                        sitio: sitio(&s.tarea.url).into(),
                        tamano: if total > 0 { tam(total as f64) } else { "—".into() }.into(),
                        velocidad: if s.vel > 0.0 { format!("{}/s", tam(s.vel)) } else { String::new() }.into(),
                        destino: carpeta.into(),
                        estado: texto.into(),
                        progreso: progreso.clamp(0.0, 1.0),
                        sel: s.sel,
                        tipo,
                    });
                }
                p.modelo.set_vec(filas);
            }
            if let Some(w) = w.upgrade() {
                let nota = mensaje.borrow().as_ref().filter(|(_, t)| t.elapsed() < Duration::from_secs(4)).map(|(m, _)| m.clone());
                let base = if curso > 0 {
                    format!("{curso} descargando · {}/s · {espera} en espera", tam(vel_total))
                } else if espera > 0 {
                    format!("{espera} en espera")
                } else {
                    "Listo".to_string()
                };
                w.set_estado(nota.unwrap_or(base).into());
            }
        });
    }

    // Modo de revisión (no lo usa el usuario): FLASHER_CAPTURA=<ruta.bmp> guarda una foto de la ventana y sale.
    // FLASHER_TEMA y FLASHER_PESTANA eligen el tema y la pestaña; FLASHER_DEMO añade filas de ejemplo.
    let captura = Timer::default();
    if let Ok(ruta) = std::env::var("FLASHER_CAPTURA") {
        if let Ok(t) = std::env::var("FLASHER_TEMA") {
            aplicar_tema(&ventana, &t);
        }
        if std::env::var("FLASHER_PESTANA").as_deref() == Ok("1") {
            ventana.set_pestana(1);
        }
        if std::env::var("FLASHER_DEMO").is_ok() {
            let demo = [
                ("http://cachefly.cachefly.net/canciones/album_completo.mp3", Estado::Completada, 48_000_000u64, 48_000_000u64),
                ("https://ejemplo.org/musica/mix_verano_2026.flac", Estado::Descargando, 100_000_000, 45_000_000),
                ("https://ejemplo.org/musica/sencillo.mp3", Estado::EnEspera, 7_300_000, 0),
                ("https://ejemplo.org/rota.mp3", Estado::Error("404".into()), 0, 0),
            ];
            for (url, estado, total, hecho) in demo {
                let t = Tarea::nueva(url, &carpeta_oficial(0));
                t.total.store(total, Relaxed);
                t.hecho.store(hecho, Relaxed);
                *t.estado.lock().unwrap() = estado;
                pest.borrow_mut()[0].lista.push(Seg { tarea: t, t: Instant::now(), bytes: hecho, vel: 0.0, sel: true });
            }
        }
        let w = ventana.as_weak();
        captura.start(TimerMode::SingleShot, Duration::from_millis(2000), move || {
            if let Some(w) = w.upgrade() {
                if let Ok(b) = w.window().take_snapshot() {
                    let (an, al) = (b.width() as usize, b.height() as usize);
                    let mut f = Vec::with_capacity(54 + an * al * 4);
                    f.extend_from_slice(b"BM");
                    f.extend_from_slice(&((54 + an * al * 4) as u32).to_le_bytes());
                    f.extend_from_slice(&[0, 0, 0, 0]);
                    f.extend_from_slice(&54u32.to_le_bytes());
                    f.extend_from_slice(&40u32.to_le_bytes());
                    f.extend_from_slice(&(an as i32).to_le_bytes());
                    f.extend_from_slice(&(-(al as i32)).to_le_bytes());
                    f.extend_from_slice(&[1, 0, 32, 0]);
                    f.extend_from_slice(&[0u8; 24]);
                    for px in b.as_bytes().chunks_exact(4) {
                        f.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                    }
                    let _ = std::fs::write(&ruta, f);
                }
            }
            let _ = slint::quit_event_loop();
        });
    }

    ventana.run().expect("error en la ventana");
    for p in pest.borrow().iter() {
        for s in &p.lista {
            s.tarea.cancelar.store(true, Relaxed); // al cerrar se detienen las descargas en curso
        }
    }
}
