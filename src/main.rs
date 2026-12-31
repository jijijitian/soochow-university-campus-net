#![windows_subsystem = "windows"]
mod app;
mod canvas;
mod config;
mod network;
mod shell;
mod view;
mod window;
use config::Config;
use std::{env, process::ExitCode};
use window::run;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn alert(s: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(s).as_ptr(),
            wide("校园网自动登录").as_ptr(),
            MB_ICONERROR,
        );
    }
}
fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let flag = |s: &str| args.iter().any(|a| a == s);
    let cli = flag("--once") || flag("--check") || flag("--force-login");
    let result = (|| -> std::io::Result<u8> {
        let exe = env::current_exe()?;
        let path = if let Some(i) = args.iter().position(|a| a == "--config" || a == "-c") {
            env::current_dir()?.join(args.get(i + 1).ok_or(std::io::ErrorKind::InvalidInput)?)
        } else {
            exe.with_file_name("config.ini")
        };
        env::set_current_dir(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
        let cfg = Config::load(&path)?;
        if cli {
            let result = network::run(&cfg, flag("--force-login"), flag("--check"));
            cfg.log(if result.online { "INFO" } else { "WARN" }, &result.detail)?;
            return Ok(u8::from(!result.online));
        }
        run(cfg, path, flag("--daemon"))
    })();
    match result {
        Ok(n) => ExitCode::from(n),
        Err(e) => {
            if !cli {
                alert(&format!("启动失败：{e}"));
            }
            ExitCode::from(2)
        }
    }
}
