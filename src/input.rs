//! Converte teclas do winit em bytes para o shell (sequências VT/xterm).

use winit::event::KeyEvent;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Modificador xterm: 1 + shift(1) + alt(2) + ctrl(4).
fn xterm_mod(mods: ModifiersState) -> u8 {
    1 + mods.shift_key() as u8 + 2 * mods.alt_key() as u8 + 4 * mods.control_key() as u8
}

fn cursor_key(letter: char, mods: ModifiersState, app_cursor: bool) -> Vec<u8> {
    let m = xterm_mod(mods);
    if m > 1 {
        format!("\x1b[1;{m}{letter}").into_bytes()
    } else if app_cursor {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// F1 a F4: `ESC O P` sozinhas, `ESC [ 1 ; m P` com modificadores.
fn f1_f4(letter: char, mods: ModifiersState) -> Vec<u8> {
    cursor_key(letter, mods, true)
}

fn tilde_key(code: u8, mods: ModifiersState) -> Vec<u8> {
    let m = xterm_mod(mods);
    if m > 1 {
        format!("\x1b[{code};{m}~").into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

/// Devolve os bytes a enviar, ou `None` se a tecla não gera entrada.
pub fn key_to_bytes(event: &KeyEvent, mods: ModifiersState, app_cursor: bool) -> Option<Vec<u8>> {
    translate(&event.logical_key, event.text.as_deref(), mods, app_cursor)
}

/// Lógica de `key_to_bytes`, separada para poder ser testada.
pub fn translate(
    key: &Key,
    text: Option<&str>,
    mods: ModifiersState,
    app_cursor: bool,
) -> Option<Vec<u8>> {
    // Tecla morta (´ ` ~ ^ ¨ no ABNT2 e ' " no US-Internacional) seguida de espaço:
    // o Windows entrega o acento como texto de uma tecla "Espaço".
    if let (Key::Named(NamedKey::Space), Some(t)) = (key, text) {
        if !mods.control_key() && t != " " && !t.is_empty() && !t.chars().any(char::is_control) {
            return Some(t.as_bytes().to_vec());
        }
    }
    if let Key::Named(named) = key {
        let bytes = match named {
            NamedKey::Enter => b"\r".to_vec(),
            NamedKey::Backspace => {
                if mods.control_key() {
                    b"\x08".to_vec()
                } else {
                    b"\x7f".to_vec()
                }
            }
            NamedKey::Tab => {
                if mods.shift_key() {
                    b"\x1b[Z".to_vec()
                } else {
                    b"\t".to_vec()
                }
            }
            NamedKey::Escape => b"\x1b".to_vec(),
            NamedKey::ArrowUp => cursor_key('A', mods, app_cursor),
            NamedKey::ArrowDown => cursor_key('B', mods, app_cursor),
            NamedKey::ArrowRight => cursor_key('C', mods, app_cursor),
            NamedKey::ArrowLeft => cursor_key('D', mods, app_cursor),
            NamedKey::Home => cursor_key('H', mods, app_cursor),
            NamedKey::End => cursor_key('F', mods, app_cursor),
            NamedKey::Insert => tilde_key(2, mods),
            NamedKey::Delete => tilde_key(3, mods),
            NamedKey::PageUp => tilde_key(5, mods),
            NamedKey::PageDown => tilde_key(6, mods),
            NamedKey::F1 => f1_f4('P', mods),
            NamedKey::F2 => f1_f4('Q', mods),
            NamedKey::F3 => f1_f4('R', mods),
            NamedKey::F4 => f1_f4('S', mods),
            NamedKey::F5 => tilde_key(15, mods),
            NamedKey::F6 => tilde_key(17, mods),
            NamedKey::F7 => tilde_key(18, mods),
            NamedKey::F8 => tilde_key(19, mods),
            NamedKey::F9 => tilde_key(20, mods),
            NamedKey::F10 => tilde_key(21, mods),
            NamedKey::F11 => tilde_key(23, mods),
            NamedKey::F12 => tilde_key(24, mods),
            NamedKey::Space => {
                if mods.control_key() {
                    vec![0]
                } else {
                    b" ".to_vec()
                }
            }
            _ => return None,
        };
        return Some(with_alt(bytes, mods, named));
    }

    if let Key::Character(s) = key {
        if mods.control_key() && !mods.alt_key() {
            let mut chars = s.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if let Some(b) = control_byte(c) {
                    return Some(vec![b]);
                }
            }
        }
        // AltGr no Windows chega como Ctrl+Alt: usa o texto já composto.
        let text = text.unwrap_or(s.as_str());
        let mut bytes = text.as_bytes().to_vec();
        // No macOS a tecla Option compõe caracteres (é o AltGr de lá).
        if mods.alt_key() && !mods.control_key() && !cfg!(target_os = "macos") {
            bytes.insert(0, 0x1b);
        }
        return Some(bytes);
    }
    None
}

fn with_alt(bytes: Vec<u8>, mods: ModifiersState, named: &NamedKey) -> Vec<u8> {
    let simple = matches!(
        named,
        NamedKey::Enter | NamedKey::Backspace | NamedKey::Escape | NamedKey::Space
    );
    if mods.alt_key() && simple {
        let mut v = vec![0x1b];
        v.extend(bytes);
        v
    } else {
        bytes
    }
}

/// Ctrl+tecla → byte de controle (Ctrl+C = 0x03, Ctrl+[ = ESC...).
pub fn control_byte(c: char) -> Option<u8> {
    match c.to_ascii_lowercase() {
        c @ 'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

/// Texto colado, com bracketed paste quando o programa pediu.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        let clean = normalized.replace("\x1b[201~", "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        normalized.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_bytes() {
        assert_eq!(control_byte('c'), Some(3));
        assert_eq!(control_byte('C'), Some(3));
        assert_eq!(control_byte('['), Some(0x1b));
        assert_eq!(control_byte('é'), None);
    }

    #[test]
    fn cursor_keys_respect_modes() {
        let none = ModifiersState::empty();
        assert_eq!(cursor_key('A', none, false), b"\x1b[A");
        assert_eq!(cursor_key('A', none, true), b"\x1bOA");
        assert_eq!(
            cursor_key('C', ModifiersState::CONTROL, false),
            b"\x1b[1;5C"
        );
        assert_eq!(f1_f4('P', none), b"\x1bOP");
        assert_eq!(f1_f4('P', ModifiersState::SHIFT), b"\x1b[1;2P");
    }

    #[test]
    fn dead_key_then_space_keeps_the_accent() {
        let none = ModifiersState::empty();
        let space = Key::Named(NamedKey::Space);
        assert_eq!(
            translate(&space, Some("~"), none, false),
            Some(b"~".to_vec())
        );
        assert_eq!(
            translate(&space, Some(" "), none, false),
            Some(b" ".to_vec())
        );
        assert_eq!(translate(&space, None, none, false), Some(b" ".to_vec()));
    }

    #[test]
    fn characters_use_composed_text() {
        let none = ModifiersState::empty();
        let a = Key::Character("a".into());
        assert_eq!(
            translate(&a, Some("á"), none, false),
            Some("á".as_bytes().to_vec())
        );
        assert_eq!(translate(&a, Some("~a"), none, false), Some(b"~a".to_vec()));
        assert_eq!(
            translate(
                &Key::Character("c".into()),
                Some("c"),
                ModifiersState::CONTROL,
                false
            ),
            Some(vec![3])
        );
        // AltGr (Ctrl+Alt no Windows) usa o texto composto.
        let altgr = ModifiersState::CONTROL | ModifiersState::ALT;
        assert_eq!(
            translate(&Key::Character("q".into()), Some("/"), altgr, false),
            Some(b"/".to_vec())
        );
    }

    #[test]
    fn paste_normalizes_newlines() {
        assert_eq!(paste_bytes("a\r\nb\nc", false), b"a\rb\rc");
        assert_eq!(paste_bytes("x", true), b"\x1b[200~x\x1b[201~");
    }
}
