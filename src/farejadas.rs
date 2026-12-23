//! Farejadas: a árvore de sessões do DogTerm (no lugar das abas).
//!
//! Cada sessão aberta a partir de outra vira filha dela e herda a pasta atual.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub type NodeId = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

impl Node {
    /// Nome mostrado na barra lateral: pasta atual, título do programa ou "Sessão N".
    pub fn label(&self) -> String {
        if let Some(t) = self
            .title
            .as_deref()
            .map(|t| strip_host(t.trim()))
            .filter(|t| !t.is_empty())
        {
            // Títulos que são só um caminho (o padrão do PowerShell) viram o nome da pasta.
            if !looks_like_path(t) {
                return t.to_string();
            }
        }
        if let Some(name) = self.cwd.as_deref().and_then(folder_name) {
            return name;
        }
        if let Some(t) = self
            .title
            .as_deref()
            .and_then(|t| folder_name(Path::new(strip_host(t.trim()))))
        {
            return t;
        }
        format!("Sessão {}", self.id)
    }
}

/// Tira o "usuário@máquina:" que o bash põe antes da pasta no título.
fn strip_host(t: &str) -> &str {
    match t.split_once(':') {
        Some((host, path)) if host.contains('@') && !host.contains(char::is_whitespace) => {
            let path = path.trim_start();
            if looks_like_path(path) { path } else { t }
        }
        _ => t,
    }
}

fn looks_like_path(t: &str) -> bool {
    let t = t.strip_prefix("Administrator: ").unwrap_or(t);
    t.starts_with('/') || t.starts_with('~') || t.get(1..3) == Some(":\\") || t.starts_with("\\\\")
}

fn folder_name(p: &Path) -> Option<String> {
    let s = p.to_string_lossy();
    let trimmed = s.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return Some(s.to_string());
    }
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    if name.ends_with(':') {
        Some(format!("{name}\\"))
    } else {
        Some(name.to_string())
    }
}

/// Uma linha da barra lateral, na ordem em que aparece.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: NodeId,
    pub depth: usize,
    pub label: String,
    pub active: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub active: Option<NodeId>,
    #[serde(default)]
    next_id: NodeId,
}

impl Tree {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Cria um nó (filho de `parent`, ou raiz) e o torna ativo.
    pub fn add(&mut self, parent: Option<NodeId>, cwd: Option<PathBuf>) -> NodeId {
        self.next_id = self
            .next_id
            .max(self.nodes.iter().map(|n| n.id).max().unwrap_or(0))
            + 1;
        let id = self.next_id;
        let parent = parent.filter(|p| self.get(*p).is_some());
        self.nodes.push(Node {
            id,
            parent,
            title: None,
            cwd,
        });
        self.active = Some(id);
        id
    }

    /// Remove um nó; os filhos sobem para o avô. Ativa o vizinho mais próximo.
    pub fn remove(&mut self, id: NodeId) {
        let order: Vec<NodeId> = self.rows().iter().map(|r| r.id).collect();
        let Some(pos) = order.iter().position(|x| *x == id) else {
            return;
        };
        let parent = self.get(id).and_then(|n| n.parent);
        for n in &mut self.nodes {
            if n.parent == Some(id) {
                n.parent = parent;
            }
        }
        self.nodes.retain(|n| n.id != id);
        if self.active == Some(id) {
            let next = order
                .get(pos + 1)
                .or_else(|| pos.checked_sub(1).and_then(|p| order.get(p)));
            self.active = next.copied().filter(|n| self.get(*n).is_some());
        }
    }

    fn children(&self, parent: Option<NodeId>) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |n| n.parent == parent)
    }

    /// Ordem de exibição: pai, depois filhos (busca em profundidade).
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<(NodeId, usize)> = self
            .children(None)
            .map(|n| (n.id, 0))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        while let Some((id, depth)) = stack.pop() {
            let Some(node) = self.get(id) else { continue };
            out.push(Row {
                id,
                depth,
                label: node.label(),
                active: self.active == Some(id),
            });
            let kids: Vec<_> = self.children(Some(id)).map(|n| (n.id, depth + 1)).collect();
            stack.extend(kids.into_iter().rev());
        }
        out
    }

    /// Ativa o próximo (`delta = 1`) ou o anterior (`-1`) na ordem da árvore.
    pub fn cycle(&mut self, delta: isize) {
        let order: Vec<NodeId> = self.rows().iter().map(|r| r.id).collect();
        if order.is_empty() {
            return;
        }
        let pos = self
            .active
            .and_then(|a| order.iter().position(|x| *x == a))
            .unwrap_or(0);
        let next = (pos as isize + delta).rem_euclid(order.len() as isize) as usize;
        self.active = Some(order[next]);
    }

    pub fn load(path: &Path) -> Option<Tree> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut tree: Tree = toml::from_str(&text).ok()?;
        // Pais que não existem mais viram raízes.
        let ids: Vec<NodeId> = tree.nodes.iter().map(|n| n.id).collect();
        for n in &mut tree.nodes {
            if n.parent.is_some_and(|p| !ids.contains(&p)) {
                n.parent = None;
            }
        }
        if tree.active.is_none_or(|a| !ids.contains(&a)) {
            tree.active = ids.first().copied();
        }
        Some(tree)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(t: &Tree) -> Vec<(usize, String)> {
        t.rows().into_iter().map(|r| (r.depth, r.label)).collect()
    }

    #[test]
    fn children_follow_their_parent() {
        let mut t = Tree::default();
        let a = t.add(None, Some("C:\\projetos".into()));
        let b = t.add(Some(a), Some("C:\\projetos\\dogterm".into()));
        let _c = t.add(None, Some("D:\\".into()));
        let _d = t.add(Some(b), None);
        assert_eq!(
            labels(&t),
            vec![
                (0, "projetos".into()),
                (1, "dogterm".into()),
                (2, "Sessão 4".into()),
                (0, "D:\\".into()),
            ]
        );
    }

    #[test]
    fn removing_a_node_lifts_its_children() {
        let mut t = Tree::default();
        let a = t.add(None, None);
        let b = t.add(Some(a), None);
        let c = t.add(Some(b), None);
        t.active = Some(b);
        t.remove(b);
        assert_eq!(t.get(c).unwrap().parent, Some(a));
        assert_eq!(t.active, Some(c));
        t.remove(c);
        t.remove(a);
        assert!(t.is_empty());
        assert_eq!(t.active, None);
    }

    #[test]
    fn cycle_wraps_around() {
        let mut t = Tree::default();
        let a = t.add(None, None);
        let b = t.add(Some(a), None);
        assert_eq!(t.active, Some(b));
        t.cycle(1);
        assert_eq!(t.active, Some(a));
        t.cycle(-1);
        assert_eq!(t.active, Some(b));
    }

    #[test]
    fn labels_prefer_program_titles_over_paths() {
        let mut n = Node {
            id: 1,
            parent: None,
            title: Some("htop".into()),
            cwd: Some("/home/paulo".into()),
        };
        assert_eq!(n.label(), "htop");
        n.title = Some("C:\\Users\\paulo\\src".into());
        assert_eq!(n.label(), "paulo");
        n.cwd = None;
        assert_eq!(n.label(), "src");
        n.title = Some("paulo@omarchy:~/projetos/dogterm".into());
        assert_eq!(n.label(), "dogterm");
        n.title = Some("paulo@servidor: htop".into());
        assert_eq!(n.label(), "paulo@servidor: htop");
    }

    #[test]
    fn save_and_load_roundtrip() {
        let mut t = Tree::default();
        let a = t.add(None, Some("/tmp".into()));
        t.add(Some(a), None);
        let path = std::env::temp_dir().join(format!("dogterm-test-{}.toml", std::process::id()));
        t.save(&path).unwrap();
        let loaded = Tree::load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(loaded.nodes, t.nodes);
        assert_eq!(loaded.active, t.active);
        let mut loaded = loaded;
        assert_eq!(loaded.add(None, None), 3);
    }
}
