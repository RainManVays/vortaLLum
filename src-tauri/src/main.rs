use serde_json::Value;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};
use tauri::{Emitter, Manager};
use vortallum::service::Service;

#[tauri::command]
async fn api(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<Service>>,
    op: String,
    args: Value,
) -> Result<Value, String> {
    let service = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.api(
            &op,
            args,
            Arc::new(move |event| {
                let channel = if event.get("comparison_id").is_some() {
                    "stand"
                } else {
                    "vortallum"
                };
                let _ = app.emit_to("main", channel, event);
            }),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

fn private_dir(base: &Path) -> io::Result<PathBuf> {
    let dir = base.join("vortallum");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Expected private directory (0700): {}", dir.display()),
        ));
    }
    Ok(dir)
}

fn instance(data: &Path, runtime: &Path) -> io::Result<Option<(File, UnixListener)>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .mode(0o600)
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(data.join("owner.lock"))?;
    let socket = runtime.join("control.sock");
    match lock.try_lock() {
        Ok(()) => {
            if socket.try_exists()? {
                fs::remove_file(&socket)?;
            }
            Ok(Some((lock, UnixListener::bind(socket)?)))
        }
        Err(fs::TryLockError::WouldBlock) => {
            for _ in 0..30 {
                if UnixStream::connect(&socket).is_ok() {
                    return Ok(None);
                }
                thread::sleep(Duration::from_millis(100))
            }
            Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "vortaLLum is busy",
            ))
        }
        Err(fs::TryLockError::Error(err)) => Err(err),
    }
}

fn base(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("vortallum {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let root = base("VORTALLUM_ROOT").unwrap_or(
        env::current_exe()?
            .parent()
            .ok_or("installation path")?
            .to_owned(),
    );
    let data = private_dir(
        &base("XDG_DATA_HOME").unwrap_or(base("HOME").ok_or("HOME")?.join(".local/share")),
    )?;
    let runtime = private_dir(&base("XDG_RUNTIME_DIR").unwrap_or_else(|| data.clone()))?;
    let Some((_lock, listener)) = instance(&data, &runtime)? else {
        return Ok(());
    };
    let service = Service::desktop(root, data)?;
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--setup")) {
        service.restart_setup()?;
    }
    let app = tauri::Builder::default()
        .manage(service.clone())
        .invoke_handler(tauri::generate_handler![api])
        .build(tauri::generate_context!())?;
    let handle = app.handle().clone();
    let owner = service.clone();
    thread::spawn(move || {
        let mut last = None;
        for stream in listener.incoming() {
            if stream.is_err() {
                break;
            }
            if last.is_some_and(|t: std::time::Instant| t.elapsed() < Duration::from_millis(600)) {
                continue;
            }
            last = Some(std::time::Instant::now());
            let Some(window) = handle.get_webview_window("main") else {
                continue;
            };
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            owner.reset(false);
        }
    });
    let timer = service.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(2));
        timer.idle();
    });
    app.run(move |_, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            service.reset(true)
        }
    });
    Ok(())
}
