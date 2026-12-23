//! O que muda de um sistema para outro: pasta do shell, fontes do sistema e tema do Omarchy.

use std::path::{Path, PathBuf};

/// Pasta atual do programa em primeiro plano no terminal `master`.
///
/// Funciona com qualquer shell, sem precisar ensinar nada a ele. No Windows não há
/// equivalente, e o DogTerm depende do que o shell anuncia (veja `osc.rs`).
#[cfg(unix)]
pub fn foreground_cwd(master: &std::fs::File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    // SAFETY: o descritor está aberto enquanto `master` existir.
    let pid = unsafe { libc::tcgetpgrp(master.as_raw_fd()) };
    (pid > 0).then(|| process_cwd(pid)).flatten()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    let path = std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    // Uma pasta apagada aparece como "/caminho (deleted)".
    path.is_dir().then_some(path)
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: libc::pid_t) -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a estrutura só tem inteiros e bytes, então zeros são válidos; o kernel
    // recebe o tamanho dela e devolve quantos bytes escreveu.
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: o kernel termina o caminho com NUL.
    let path = unsafe { CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
    (!path.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(path.to_bytes())))
}

/// Pasta inicial quando nenhuma foi pedida. Um .app do macOS começa em "/".
pub fn initial_dir() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") || std::env::current_dir().ok()? != Path::new("/") {
        return None;
    }
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Família que o fontconfig escolhe para um nome genérico ("monospace", "sans-serif").
#[cfg(all(unix, not(target_os = "macos")))]
pub fn system_font(generic: &str) -> Option<String> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", generic])
        .output()
        .ok()?;
    let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn system_font(_generic: &str) -> Option<String> {
    None
}

/// Tema atual do Omarchy.
#[derive(Clone, Debug, PartialEq)]
pub struct OmarchyTheme {
    /// Conteúdo do `colors.toml`.
    pub colors: String,
    pub light: bool,
}

fn omarchy_dir() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let dir = PathBuf::from(std::env::var_os("HOME")?).join(".config/omarchy/current");
    dir.is_dir().then_some(dir)
}

pub fn omarchy_theme() -> Option<OmarchyTheme> {
    read_omarchy_theme(&omarchy_dir()?.join("theme"))
}

fn read_omarchy_theme(dir: &Path) -> Option<OmarchyTheme> {
    Some(OmarchyTheme {
        colors: std::fs::read_to_string(dir.join("colors.toml")).ok()?,
        light: dir.join("light.mode").exists(),
    })
}

/// Chama `on_change` quando o tema do Omarchy muda, até ela devolver `false`.
/// Fora do Omarchy não faz nada.
pub fn watch_omarchy(on_change: impl Fn(OmarchyTheme) -> bool + Send + 'static) {
    let Some(dir) = omarchy_dir() else { return };
    let dir = dir.join("theme");
    std::thread::spawn(move || {
        let mut last = read_omarchy_theme(&dir);
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            // Durante a troca a pasta some por um instante: espera a próxima volta.
            let Some(now) = read_omarchy_theme(&dir) else {
                continue;
            };
            if last.as_ref() != Some(&now) {
                if !on_change(now.clone()) {
                    return;
                }
                last = Some(now);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn reads_the_cwd_of_a_process() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        let pid = std::process::id() as libc::pid_t;
        assert_eq!(super::process_cwd(pid), Some(here));
    }
}
