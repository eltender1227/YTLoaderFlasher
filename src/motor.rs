//! Motor de descargas de YTLoader Flasher (equivalente a ytl-mds): rangos en paralelo, o un solo flujo
//! cuando el servidor no acepta rangos; pausa, reanudación y cancelación.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PARTE: u64 = 4 * 1024 * 1024;
const BLOQUE: usize = 256 * 1024;
const REINTENTOS: u32 = 5;
const CANCELADA: &str = "cancelada";

#[derive(Clone, PartialEq)]
pub enum Estado {
    Preparando,
    Instalando, // baja yt-dlp la primera vez que hace falta
    EnEspera,
    Descargando,
    Convirtiendo,
    Pausada,
    Completada,
    Cancelada,
    Error(String),
}

impl Estado {
    pub fn texto(&self) -> String {
        match self {
            Estado::Preparando => "Leyendo información…".into(),
            Estado::Instalando => "Descargando yt-dlp (solo la primera vez)…".into(),
            Estado::EnEspera => "En espera".into(),
            Estado::Descargando => "Descargando".into(),
            Estado::Convirtiendo => "Convirtiendo…".into(),
            Estado::Pausada => "En pausa".into(),
            Estado::Completada => "Completada".into(),
            Estado::Cancelada => "Cancelada".into(),
            Estado::Error(e) => format!("Error: {e}"),
        }
    }
    pub fn terminada(&self) -> bool {
        matches!(self, Estado::Completada | Estado::Cancelada | Estado::Error(_))
    }
}

pub struct Tarea {
    pub url: String,
    pub destino: String,
    pub nombre: String,
    pub titulo: String, // lo que se muestra en la tabla (en las listas .ytl viene del archivo)
    pub formato: String, // «original» = sin convertir
    pub calidad: String,
    pub audio: bool,                       // pestaña Música (con calidad) o Video
    pub ytdlp: AtomicBool,                 // el enlace es una página de video: se baja con yt-dlp
    pub titulo_vivo: Mutex<Option<String>>, // título real que informa yt-dlp
    pub cancelar: AtomicBool,
    pub pausa: AtomicBool,
    pub hecho: AtomicU64,
    pub total: AtomicU64, // 0 = tamaño desconocido
    pub estado: Mutex<Estado>,
}

impl Tarea {
    pub fn nueva(url: &str, carpeta: &str) -> Arc<Tarea> {
        Self::con_titulo(url, carpeta, "")
    }
    pub fn con_titulo(url: &str, carpeta: &str, titulo: &str) -> Arc<Tarea> {
        Self::con_opciones(url, carpeta, titulo, crate::opciones::ORIGINAL, "")
    }
    pub fn con_opciones(url: &str, carpeta: &str, titulo: &str, formato: &str, calidad: &str) -> Arc<Tarea> {
        let nombre = nombre_de_url(url);
        let destino = libre(Path::new(carpeta), &nombre);
        Arc::new(Tarea {
            url: url.to_string(),
            destino,
            titulo: if titulo.is_empty() { nombre.clone() } else { titulo.to_string() },
            formato: formato.to_string(),
            calidad: calidad.to_string(),
            audio: !calidad.is_empty(),
            ytdlp: AtomicBool::new(crate::ytdlp::es_sitio_de_video(url)),
            titulo_vivo: Mutex::new(None),
            nombre,
            cancelar: AtomicBool::new(false),
            pausa: AtomicBool::new(false),
            hecho: AtomicU64::new(0),
            total: AtomicU64::new(0),
            estado: Mutex::new(Estado::Preparando),
        })
    }
    pub fn estado(&self) -> Estado {
        self.estado.lock().unwrap().clone()
    }
    pub fn titulo_actual(&self) -> String {
        self.titulo_vivo.lock().unwrap().clone().unwrap_or_else(|| self.titulo.clone())
    }
}

fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let v = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = v {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn nombre_de_url(url: &str) -> String {
    let sin = url.split(['?', '#']).next().unwrap_or(url);
    let ultimo = sin.rsplit('/').next().unwrap_or("");
    let n: String = decodificar(ultimo)
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() { "descarga.bin".into() } else { n }
}

/// Ruta que no pisa un archivo existente: «nombre (1).ext».
fn libre(carpeta: &Path, nombre: &str) -> String {
    let p = carpeta.join(nombre);
    if !p.exists() {
        return p.to_string_lossy().into_owned();
    }
    let (base, ext) = match nombre.rfind('.') {
        Some(i) if i > 0 => (&nombre[..i], &nombre[i..]),
        _ => (nombre, ""),
    };
    for n in 1..1000 {
        let c = carpeta.join(format!("{base} ({n}){ext}"));
        if !c.exists() {
            return c.to_string_lossy().into_owned();
        }
    }
    p.to_string_lossy().into_owned()
}

#[cfg(windows)]
fn escribir_en(f: &File, buf: &[u8], pos: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut hecho = 0;
    while hecho < buf.len() {
        hecho += f.seek_write(&buf[hecho..], pos + hecho as u64)?;
    }
    Ok(())
}

#[cfg(unix)]
fn escribir_en(f: &File, buf: &[u8], pos: u64) -> std::io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(buf, pos)
}

/// Punto de control: cancelar, o esperar mientras esté en pausa.
fn control(t: &Tarea) -> Result<(), String> {
    if t.cancelar.load(Relaxed) {
        return Err(CANCELADA.into());
    }
    if t.pausa.load(Relaxed) {
        *t.estado.lock().unwrap() = Estado::Pausada;
        while t.pausa.load(Relaxed) {
            if t.cancelar.load(Relaxed) {
                return Err(CANCELADA.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        *t.estado.lock().unwrap() = Estado::Descargando;
    }
    Ok(())
}

fn es_html(r: &ureq::Response) -> bool {
    r.header("Content-Type").map_or(false, |v| v.to_ascii_lowercase().contains("text/html"))
}

/// (tamaño total, acepta rangos, es una página web y no un archivo)
fn sondear(agent: &ureq::Agent, url: &str) -> Result<(Option<u64>, bool, bool), String> {
    if let Ok(r) = agent.head(url).call() {
        if es_html(&r) {
            return Ok((None, false, true));
        }
        let largo = r.header("Content-Length").and_then(|v| v.parse::<u64>().ok());
        let rangos = r.header("Accept-Ranges").map_or(false, |v| v.to_ascii_lowercase().contains("bytes"));
        if largo.is_some() {
            return Ok((largo, rangos, false));
        }
    }
    let r = agent.get(url).set("Range", "bytes=0-0").call().map_err(|e| e.to_string())?;
    if es_html(&r) {
        return Ok((None, false, true));
    }
    if r.status() == 206 {
        let total = r.header("Content-Range").and_then(|v| v.rsplit('/').next()).and_then(|v| v.parse::<u64>().ok());
        return Ok((total, true, false));
    }
    Ok((r.header("Content-Length").and_then(|v| v.parse().ok()), false, false))
}

fn parte(agent: &ureq::Agent, t: &Tarea, f: &File, ini: u64, fin: u64) -> Result<(), String> {
    let mut ultimo = String::new();
    for intento in 1..=REINTENTOS {
        let mut contado = 0u64;
        let r = (|| -> Result<(), String> {
            control(t)?;
            let resp = agent.get(&t.url).set("Range", &format!("bytes={ini}-{fin}")).call().map_err(|e| e.to_string())?;
            if resp.status() != 206 {
                return Err("el servidor dejó de aceptar rangos".into());
            }
            let mut lector = resp.into_reader();
            let mut buf = vec![0u8; BLOQUE];
            let mut pos = ini;
            while pos <= fin {
                control(t)?;
                let quiero = BLOQUE.min((fin - pos + 1) as usize);
                let n = lector.read(&mut buf[..quiero]).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("parte incompleta".into());
                }
                escribir_en(f, &buf[..n], pos).map_err(|e| e.to_string())?;
                pos += n as u64;
                contado += n as u64;
                t.hecho.fetch_add(n as u64, Relaxed);
            }
            Ok(())
        })();
        match r {
            Ok(()) => return Ok(()),
            Err(e) if e == CANCELADA => return Err(e),
            Err(e) => {
                t.hecho.fetch_sub(contado, Relaxed);
                ultimo = e;
                std::thread::sleep(Duration::from_millis(500 * 2u64.pow(intento - 1)));
            }
        }
    }
    Err(format!("{ultimo}"))
}

fn paralela(agent: &ureq::Agent, t: &Arc<Tarea>, total: u64, hilos: usize) -> Result<(), String> {
    let f = Arc::new(OpenOptions::new().write(true).create(true).truncate(true).open(&t.destino).map_err(|e| e.to_string())?);
    f.set_len(total).map_err(|e| e.to_string())?;
    let n_partes = ((total + PARTE - 1) / PARTE) as usize;
    let sig = Arc::new(AtomicUsize::new(0));
    let fallo: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let mut manos = Vec::new();
    for _ in 0..hilos.min(n_partes) {
        let (agent, t, f, sig, fallo) = (agent.clone(), t.clone(), f.clone(), sig.clone(), fallo.clone());
        manos.push(std::thread::spawn(move || loop {
            let i = sig.fetch_add(1, Relaxed);
            if i >= n_partes || fallo.lock().unwrap().is_some() {
                break;
            }
            let ini = i as u64 * PARTE;
            let fin = (ini + PARTE).min(total) - 1;
            if let Err(e) = parte(&agent, &t, &f, ini, fin) {
                let mut g = fallo.lock().unwrap();
                if g.is_none() || e != CANCELADA {
                    *g = Some(e);
                }
                break;
            }
        }));
    }
    for m in manos {
        let _ = m.join();
    }
    if let Some(e) = fallo.lock().unwrap().take() {
        return Err(e);
    }
    let tam = std::fs::metadata(&t.destino).map(|m| m.len()).unwrap_or(0);
    if tam != total {
        return Err(format!("tamaño incorrecto: {tam} de {total} bytes"));
    }
    Ok(())
}

fn simple(agent: &ureq::Agent, t: &Tarea) -> Result<(), String> {
    let resp = agent.get(&t.url).call().map_err(|e| e.to_string())?;
    if let Some(l) = resp.header("Content-Length").and_then(|v| v.parse::<u64>().ok()) {
        t.total.store(l, Relaxed);
    }
    let mut lector = resp.into_reader();
    let mut f = File::create(&t.destino).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; BLOQUE];
    loop {
        control(t)?;
        let n = lector.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        t.hecho.fetch_add(n as u64, Relaxed);
    }
    Ok(())
}

fn agente() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(20))
        .build()
}

/// Al agregar el enlace: lee el tamaño y deja la tarea «En espera» (o con el error).
pub fn consultar(t: Arc<Tarea>) {
    if t.ytdlp.load(Relaxed) {
        // YouTube y similares: no hay archivo que medir; yt-dlp informa el título al descargar
        let mut e = t.estado.lock().unwrap();
        if *e == Estado::Preparando {
            *e = Estado::EnEspera;
        }
        return;
    }
    match sondear(&agente(), &t.url) {
        Ok((_, _, true)) => {
            t.ytdlp.store(true, Relaxed); // es una página (no un archivo): se baja con yt-dlp
            let mut e = t.estado.lock().unwrap();
            if *e == Estado::Preparando {
                *e = Estado::EnEspera;
            }
        }
        Ok((total, _, _)) => {
            if let Some(n) = total {
                t.total.store(n, Relaxed);
            }
            let mut e = t.estado.lock().unwrap();
            if *e == Estado::Preparando {
                *e = Estado::EnEspera;
            }
        }
        Err(e) => *t.estado.lock().unwrap() = Estado::Error(e),
    }
}

/// Convierte el archivo descargado con ffmpeg (si el formato elegido no es «original») y borra el original.
/// Devuelve la ruta final. Se puede cancelar mientras convierte.
pub fn convertir(t: &Tarea) -> Result<String, String> {
    let Some((ext, args)) = crate::opciones::argumentos(&t.formato, &t.calidad) else {
        return Ok(t.destino.clone());
    };
    let origen = Path::new(&t.destino);
    if origen.extension().map(|e| e.to_ascii_lowercase()) == Some(ext.into()) {
        return Ok(t.destino.clone()); // ya está en ese formato
    }
    *t.estado.lock().unwrap() = Estado::Convirtiendo;
    let ffmpeg = crate::ffmpeg::asegurar()?;
    let carpeta = origen.parent().unwrap_or(Path::new("."));
    let base = origen.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "salida".into());
    let salida = libre(carpeta, &format!("{base}.{ext}"));
    let mut cmd = std::process::Command::new(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"]).arg(origen).args(&args).arg(&salida);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sin ventana de consola
    }
    let mut hijo = cmd.spawn().map_err(|e| format!("no se pudo ejecutar ffmpeg: {e}"))?;
    let mut err = hijo.stderr.take();
    let lector = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let estado = loop {
        if t.cancelar.load(Relaxed) {
            let _ = hijo.kill();
            let _ = hijo.wait();
            let _ = std::fs::remove_file(&salida);
            return Err(CANCELADA.into());
        }
        match hijo.try_wait() {
            Ok(Some(e)) => break e,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let msg = lector.join().unwrap_or_default();
    if !estado.success() {
        let _ = std::fs::remove_file(&salida);
        let ultima = msg.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("error desconocido");
        return Err(format!("ffmpeg no pudo convertir: {ultima}"));
    }
    let _ = std::fs::remove_file(origen);
    Ok(salida)
}

/// Consulta muchas tareas con pocos hilos (una lista .ytl puede traer 2000 enlaces: nunca un hilo por cada una).
pub fn consultar_lote(tareas: Vec<Arc<Tarea>>) {
    let cola = Arc::new(Mutex::new(tareas.into_iter().collect::<std::collections::VecDeque<_>>()));
    for _ in 0..4 {
        let cola = cola.clone();
        std::thread::spawn(move || loop {
            let t = cola.lock().unwrap().pop_front();
            match t {
                Some(t) if !t.cancelar.load(Relaxed) => consultar(t),
                Some(_) => {}
                None => break,
            }
        });
    }
}

/// Descarga con yt-dlp (YouTube y demás páginas de video). Cada tarea usa su carpeta temporal, que se borra al
/// terminar, se cancele o falle. yt-dlp convierte con el ffmpeg incluido. La pausa no está disponible aquí.
fn con_ytdlp(t: &Arc<Tarea>) -> Result<(), String> {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let carpeta = Path::new(&t.destino).parent().unwrap_or(Path::new(".")).to_path_buf();
    std::fs::create_dir_all(&carpeta).map_err(|e| e.to_string())?;
    let exe = crate::ytdlp::asegurar(t)?;
    control(t)?;
    *t.estado.lock().unwrap() = Estado::Preparando;
    t.hecho.store(0, Relaxed);
    t.total.store(0, Relaxed);
    let necesita_ffmpeg = !(t.audio && t.formato == crate::opciones::ORIGINAL);
    let ffmpeg = if necesita_ffmpeg { Some(crate::ffmpeg::asegurar()?) } else { None };

    let unico = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = carpeta.join(format!(".flasher_tmp_{}_{unico}", std::process::id()));
    let limpiar = |tmp: &Path| {
        let _ = std::fs::remove_dir_all(tmp);
    };

    let mut cmd = Command::new(&exe);
    cmd.args(["--ignore-config", "--newline", "--no-playlist", "--no-mtime", "--windows-filenames", "--no-warnings"]);
    if let Some(f) = &ffmpeg {
        cmd.arg("--ffmpeg-location").arg(f);
    }
    cmd.arg("-P").arg(&carpeta).arg("-P").arg(format!("temp:{}", tmp.display()));
    cmd.args(["-o", "%(title).120s.%(ext)s"]);
    cmd.args(crate::ytdlp::argumentos(&t.formato, &t.calidad, t.audio));
    cmd.args(["--progress-template", "download:FLASHER|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s"]);
    cmd.args(["--print", "before_dl:FLASHERTITULO|%(title)s", "--print", "after_move:FLASHERFILE|%(filepath)s", "--no-quiet"]);
    cmd.arg("--").arg(&t.url);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // sin ventana de consola
    }
    let mut hijo = cmd.spawn().map_err(|e| format!("no se pudo ejecutar yt-dlp: {e}"))?;
    let salida = hijo.stdout.take().unwrap();
    let errores = hijo.stderr.take().unwrap();
    let t2 = t.clone();
    let lector = std::thread::spawn(move || {
        for l in std::io::BufReader::new(salida).lines().map_while(Result::ok) {
            if let Some(r) = l.strip_prefix("FLASHERTITULO|") {
                *t2.titulo_vivo.lock().unwrap() = Some(r.to_string());
                *t2.estado.lock().unwrap() = Estado::Descargando;
            } else if let Some(r) = l.strip_prefix("FLASHER|") {
                let mut p = r.split('|').map(|x| x.trim().parse::<u64>().ok());
                let (hecho, total, estimado) = (p.next().flatten(), p.next().flatten(), p.next().flatten());
                if let Some(n) = total.or(estimado) {
                    t2.total.store(n, Relaxed);
                }
                if let Some(h) = hecho {
                    t2.hecho.store(h, Relaxed);
                }
                *t2.estado.lock().unwrap() = Estado::Descargando;
            } else if l.starts_with("[ExtractAudio]") || l.starts_with("[Merger]") || l.starts_with("[VideoRemuxer]") || l.starts_with("[VideoConvertor]") {
                *t2.estado.lock().unwrap() = Estado::Convirtiendo;
            }
        }
    });
    let lector_err = std::thread::spawn(move || {
        std::io::BufReader::new(errores).lines().map_while(Result::ok).filter(|l| l.starts_with("ERROR")).last().unwrap_or_default()
    });
    let estado = loop {
        if t.cancelar.load(Relaxed) {
            let _ = hijo.kill();
            let _ = hijo.wait();
            limpiar(&tmp);
            return Err(CANCELADA.into());
        }
        match hijo.try_wait() {
            Ok(Some(e)) => break e,
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => {
                limpiar(&tmp);
                return Err(e.to_string());
            }
        }
    };
    let _ = lector.join();
    let error = lector_err.join().unwrap_or_default();
    limpiar(&tmp);
    if !estado.success() {
        let motivo = error.trim_start_matches("ERROR:").trim();
        return Err(if motivo.is_empty() { "yt-dlp falló (prueba Archivo > Actualizar yt-dlp)".into() } else { format!("yt-dlp: {motivo}") });
    }
    Ok(())
}

/// Ejecuta la descarga completa (se llama desde un hilo propio). Deja el resultado en `t.estado`.
pub fn ejecutar(t: Arc<Tarea>, hilos: usize) {
    let agent = agente();
    let r = (|| -> Result<(), String> {
        if let Some(dir) = Path::new(&t.destino).parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        *t.estado.lock().unwrap() = Estado::Preparando;
        control(&t)?;
        if t.ytdlp.load(Relaxed) {
            return con_ytdlp(&t);
        }
        let (total, rangos, pagina) = sondear(&agent, &t.url)?;
        if pagina {
            t.ytdlp.store(true, Relaxed);
            return con_ytdlp(&t);
        }
        if let Some(n) = total {
            t.total.store(n, Relaxed);
        }
        *t.estado.lock().unwrap() = Estado::Descargando;
        match (total, rangos) {
            (Some(n), true) if n > 2 * PARTE && hilos > 1 => paralela(&agent, &t, n, hilos),
            _ => simple(&agent, &t),
        }
    })();
    // Si la descarga salió bien y se pidió otro formato, se convierte con ffmpeg
    let mut conservar = false; // si falla la conversión, el archivo descargado se queda
    let con_yt = t.ytdlp.load(Relaxed); // yt-dlp ya convierte y limpia por su cuenta
    let r = match r {
        Ok(()) if con_yt => Ok(()),
        Ok(()) => match convertir(&t) {
            Ok(_) => Ok(()),
            Err(e) => {
                conservar = e != CANCELADA;
                Err(e)
            }
        },
        otro => otro,
    };
    let nuevo = match r {
        Ok(()) => Estado::Completada,
        Err(e) if e == CANCELADA => {
            if !con_yt {
                let _ = std::fs::remove_file(&t.destino);
            }
            Estado::Cancelada
        }
        Err(e) => {
            if !conservar && !con_yt {
                let _ = std::fs::remove_file(&t.destino);
            }
            Estado::Error(if conservar { format!("descargado, pero {e}") } else { e })
        }
    };
    *t.estado.lock().unwrap() = nuevo;
}
