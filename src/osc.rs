//! Lê a pasta atual que o shell anuncia (OSC 7 e OSC 9;9) sem atrapalhar o emulador.
//!
//! O alacritty_terminal ignora essas sequências, então a saída do PTY passa por
//! aqui antes: os bytes seguem intactos e só observamos o caminho.

use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{ChildEvent, EventedPty, EventedReadWrite, Pty};
use polling::{Event, PollMode, Poller};

/// Máquina de estados que acha `ESC ] ... BEL` ou `ESC ] ... ESC \`.
#[derive(Default)]
pub struct Scanner {
    state: State,
    buf: Vec<u8>,
}

#[derive(Default, PartialEq)]
enum State {
    #[default]
    Ground,
    Esc,
    Osc,
    OscEsc,
}

const MAX_OSC: usize = 4096;

impl Scanner {
    /// Processa bytes e devolve a última pasta anunciada neles, se houver.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<PathBuf> {
        let mut found = None;
        for &b in bytes {
            self.state = match (&self.state, b) {
                (State::Ground, 0x1b) => State::Esc,
                (State::Ground, _) => State::Ground,
                (State::Esc, b']') => {
                    self.buf.clear();
                    State::Osc
                }
                (State::Esc, 0x1b) => State::Esc,
                (State::Esc, _) => State::Ground,
                (State::Osc, 0x07) => {
                    found = parse_osc(&self.buf).or(found);
                    State::Ground
                }
                (State::Osc, 0x1b) => State::OscEsc,
                (State::Osc, _) => {
                    if self.buf.len() < MAX_OSC {
                        self.buf.push(b);
                        State::Osc
                    } else {
                        State::Ground
                    }
                }
                (State::OscEsc, b'\\') => {
                    found = parse_osc(&self.buf).or(found);
                    State::Ground
                }
                (State::OscEsc, b']') => {
                    self.buf.clear();
                    State::Osc
                }
                (State::OscEsc, _) => State::Ground,
            };
        }
        found
    }
}

fn parse_osc(body: &[u8]) -> Option<PathBuf> {
    let text = std::str::from_utf8(body).ok()?;
    if let Some(rest) = text.strip_prefix("7;") {
        // file://host/caminho (com %XX)
        let rest = rest.strip_prefix("file://")?;
        let path = &rest[rest.find('/')?..];
        let decoded = percent_decode(path);
        // file:///C:/Users → C:/Users no Windows
        let fixed = match decoded.as_bytes() {
            [b'/', d, b':', ..] if d.is_ascii_alphabetic() => decoded[1..].replace('/', "\\"),
            _ => decoded,
        };
        return Some(PathBuf::from(fixed));
    }
    if let Some(rest) = text.strip_prefix("9;9;") {
        let path = rest.trim_matches('"');
        return (!path.is_empty()).then(|| PathBuf::from(path));
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

type Callback = Arc<dyn Fn(PathBuf) + Send + Sync>;

/// Leitor que observa os bytes do PTY.
pub struct ScanReader {
    inner: *mut <Pty as EventedReadWrite>::Reader,
    scanner: Scanner,
    on_cwd: Callback,
}

// O ponteiro aponta para dentro do `Pty` que mora no mesmo `ScanPty` e é
// atualizado a cada chamada de `reader()`, sempre na thread do PTY.
unsafe impl Send for ScanReader {}

impl Read for ScanReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // SAFETY: veja o comentário acima; `inner` é renovado antes de cada uso.
        let n = unsafe { (*self.inner).read(out)? };
        if let Some(cwd) = self.scanner.feed(&out[..n]) {
            (self.on_cwd)(cwd);
        }
        Ok(n)
    }
}

/// Um `Pty` com o leitor observado.
pub struct ScanPty {
    pty: Pty,
    reader: ScanReader,
}

impl ScanPty {
    pub fn new(mut pty: Pty, on_cwd: Callback) -> Self {
        let inner = pty.reader() as *mut _;
        Self {
            pty,
            reader: ScanReader {
                inner,
                scanner: Scanner::default(),
                on_cwd,
            },
        }
    }
}

impl EventedReadWrite for ScanPty {
    type Reader = ScanReader;
    type Writer = <Pty as EventedReadWrite>::Writer;

    unsafe fn register(
        &mut self,
        poll: &Arc<Poller>,
        event: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        unsafe { self.pty.register(poll, event, mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.pty.reregister(poll, event, mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.pty.deregister(poll)
    }

    fn reader(&mut self) -> &mut Self::Reader {
        self.reader.inner = self.pty.reader() as *mut _;
        &mut self.reader
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.pty.writer()
    }
}

impl EventedPty for ScanPty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.pty.next_child_event()
    }
}

impl OnResize for ScanPty {
    fn on_resize(&mut self, size: WindowSize) {
        self.pty.on_resize(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc7_with_bel_and_st() {
        let mut s = Scanner::default();
        assert_eq!(
            s.feed(b"abc\x1b]7;file://pc/home/paulo/meu%20projeto\x07def"),
            Some("/home/paulo/meu projeto".into())
        );
        assert_eq!(
            s.feed(b"\x1b]7;file://pc/C:/Users/paulo\x1b\\"),
            Some("C:\\Users\\paulo".into())
        );
    }

    #[test]
    fn osc9_9_from_windows_shells() {
        let mut s = Scanner::default();
        assert_eq!(
            s.feed(b"\x1b]9;9;\"C:\\src\\dogterm\"\x07"),
            Some("C:\\src\\dogterm".into())
        );
    }

    #[test]
    fn split_across_reads_and_other_oscs_ignored() {
        let mut s = Scanner::default();
        assert_eq!(s.feed(b"\x1b]0;titulo\x07\x1b]9;9;D:\\da"), None);
        assert_eq!(s.feed(b"dos\x1b\\"), Some("D:\\dados".into()));
        assert_eq!(s.feed(b"\x1b[31mtexto\x1b[0m"), None);
    }
}
