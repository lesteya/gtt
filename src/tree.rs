//! Модель дерева файлов: папки и файлы, раскрытие, курсор.
//! Папки не склеиваются; сначала папки, потом файлы; при создании всё раскрыто.

#[derive(Debug, Clone)]
pub enum Kind<T> {
    Dir { expanded: bool },
    File(T),
}

#[derive(Debug, Clone)]
pub struct Node<T> {
    pub name: String,
    /// Полный путь от корня дерева.
    pub path: String,
    pub depth: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub kind: Kind<T>,
}

impl<T> Node<T> {
    pub fn is_dir(&self) -> bool {
        matches!(self.kind, Kind::Dir { .. })
    }

    pub fn file(&self) -> Option<&T> {
        match &self.kind {
            Kind::File(t) => Some(t),
            Kind::Dir { .. } => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tree<T> {
    nodes: Vec<Node<T>>,
    roots: Vec<usize>,
    visible: Vec<usize>,
    /// Индекс в списке видимых узлов.
    pub cursor: usize,
    /// Первая видимая строка окна (обновляется при рендере).
    pub offset: usize,
}

fn sort_key(name: &str) -> (String, String) {
    (name.to_lowercase(), name.to_owned())
}

impl<T> Tree<T> {
    /// Строит дерево из путей (`a/b/c.txt`).
    pub fn build(items: impl IntoIterator<Item = (String, T)>) -> Tree<T> {
        let mut nodes: Vec<Node<T>> = Vec::new();
        let mut roots: Vec<usize> = Vec::new();
        for (path, item) in items {
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let Some((file, dirs)) = parts.split_last() else {
                continue;
            };
            let mut parent: Option<usize> = None;
            let mut prefix = String::new();
            for (depth, dir) in dirs.iter().enumerate() {
                if !prefix.is_empty() {
                    prefix.push('/');
                }
                prefix.push_str(dir);
                let siblings = match parent {
                    Some(p) => &nodes[p].children,
                    None => &roots,
                };
                let found = siblings
                    .iter()
                    .copied()
                    .find(|&i| nodes[i].is_dir() && nodes[i].name == *dir);
                let idx = match found {
                    Some(i) => i,
                    None => {
                        let i = nodes.len();
                        nodes.push(Node {
                            name: dir.to_string(),
                            path: prefix.clone(),
                            depth,
                            parent,
                            children: Vec::new(),
                            kind: Kind::Dir { expanded: true },
                        });
                        match parent {
                            Some(p) => nodes[p].children.push(i),
                            None => roots.push(i),
                        }
                        i
                    }
                };
                parent = Some(idx);
            }
            let i = nodes.len();
            nodes.push(Node {
                name: file.to_string(),
                path: path.clone(),
                depth: dirs.len(),
                parent,
                children: Vec::new(),
                kind: Kind::File(item),
            });
            match parent {
                Some(p) => nodes[p].children.push(i),
                None => roots.push(i),
            }
        }
        let order = |nodes: &Vec<Node<T>>, v: &mut Vec<usize>| {
            v.sort_by(|&a, &b| {
                let (na, nb) = (&nodes[a], &nodes[b]);
                nb.is_dir()
                    .cmp(&na.is_dir())
                    .then_with(|| sort_key(&na.name).cmp(&sort_key(&nb.name)))
            });
        };
        order(&nodes, &mut roots);
        for i in 0..nodes.len() {
            let mut ch = std::mem::take(&mut nodes[i].children);
            order(&nodes, &mut ch);
            nodes[i].children = ch;
        }
        let mut t = Tree {
            nodes,
            roots,
            visible: Vec::new(),
            cursor: 0,
            offset: 0,
        };
        t.refresh();
        t
    }

    fn refresh(&mut self) {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<usize> = self.roots.iter().rev().copied().collect();
        while let Some(i) = stack.pop() {
            out.push(i);
            if let Kind::Dir { expanded: true } = self.nodes[i].kind {
                stack.extend(self.nodes[i].children.iter().rev());
            }
        }
        self.visible = out;
        self.cursor = self.cursor.min(self.visible.len().saturating_sub(1));
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn visible(&self) -> &[usize] {
        &self.visible
    }

    pub fn node(&self, i: usize) -> &Node<T> {
        &self.nodes[i]
    }

    pub fn nodes(&self) -> &[Node<T>] {
        &self.nodes
    }

    /// Узел под курсором.
    pub fn current(&self) -> Option<usize> {
        self.visible.get(self.cursor).copied()
    }

    pub fn current_file(&self) -> Option<&T> {
        self.current().and_then(|i| self.nodes[i].file())
    }

    pub fn move_by(&mut self, delta: isize) {
        let max = self.visible.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(max);
    }

    pub fn first(&mut self) {
        self.cursor = 0;
    }

    pub fn last(&mut self) {
        self.cursor = self.visible.len().saturating_sub(1);
    }

    fn set_expanded(&mut self, i: usize, value: bool) {
        if let Kind::Dir { expanded } = &mut self.nodes[i].kind {
            *expanded = value;
        }
    }

    fn put_cursor(&mut self, node: usize) {
        if let Some(p) = self.visible.iter().position(|&v| v == node) {
            self.cursor = p;
        }
    }

    /// `l`: раскрыть папку и поставить курсор на первый элемент внутри.
    pub fn enter(&mut self) {
        let Some(i) = self.current() else { return };
        if !self.nodes[i].is_dir() {
            return;
        }
        self.set_expanded(i, true);
        self.refresh();
        if let Some(&first) = self.nodes[i].children.first() {
            self.put_cursor(first);
        }
    }

    /// `h`: курсор на родительскую папку и свернуть её. На верхнем уровне
    /// раскрытая папка сворачивается сама.
    pub fn leave(&mut self) {
        let Some(i) = self.current() else { return };
        match self.nodes[i].parent {
            Some(p) => {
                self.set_expanded(p, false);
                self.refresh();
                self.put_cursor(p);
            }
            None => {
                if self.nodes[i].is_dir() {
                    self.set_expanded(i, false);
                    self.refresh();
                    self.put_cursor(i);
                }
            }
        }
    }

    /// Пробел на папке: раскрыть или свернуть.
    pub fn toggle(&mut self) {
        let Some(i) = self.current() else { return };
        if let Kind::Dir { expanded } = self.nodes[i].kind {
            self.set_expanded(i, !expanded);
            self.refresh();
            self.put_cursor(i);
        }
    }

    /// Все файлы в поддереве узла (для файла — он сам).
    pub fn files_under(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            match self.nodes[n].kind {
                Kind::File(_) => out.push(n),
                Kind::Dir { .. } => stack.extend(self.nodes[n].children.iter().rev()),
            }
        }
        out
    }

    /// Все файлы дерева в порядке показа.
    pub fn all_files(&self) -> Vec<usize> {
        self.roots
            .iter()
            .flat_map(|&r| self.files_under(r))
            .collect()
    }

    /// Ставит курсор на узел с путём `path`, раскрывая папки над ним.
    pub fn reveal(&mut self, path: &str) -> bool {
        let Some(i) = self.nodes.iter().position(|n| n.path == path) else {
            return false;
        };
        let mut p = self.nodes[i].parent;
        while let Some(d) = p {
            self.set_expanded(d, true);
            p = self.nodes[d].parent;
        }
        self.refresh();
        self.put_cursor(i);
        true
    }

    /// Пути раскрытых и свёрнутых папок (для сохранения состояния при перечитывании).
    pub fn collapsed_dirs(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Dir { expanded: false }))
            .map(|n| n.path.clone())
            .collect()
    }

    pub fn collapse_paths(&mut self, paths: &[String]) {
        for i in 0..self.nodes.len() {
            if self.nodes[i].is_dir() && paths.contains(&self.nodes[i].path) {
                self.set_expanded(i, false);
            }
        }
        self.refresh();
    }

    /// Держит курсор в окне высотой `height` с отступом.
    pub fn scroll_into_view(&mut self, height: usize) {
        let h = height.max(1);
        let margin = if h > 6 { 2 } else { 0 };
        if self.cursor < self.offset + margin {
            self.offset = self.cursor.saturating_sub(margin);
        } else if self.cursor + margin >= self.offset + h {
            self.offset = self.cursor + margin + 1 - h;
        }
        self.offset = self.offset.min(self.visible.len().saturating_sub(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree<u32> {
        Tree::build(
            [
                "src/ui/app.rs",
                "src/main.rs",
                "README.md",
                "src/ui/Theme.rs",
                "docs/a.md",
                "build.rs",
            ]
            .iter()
            .enumerate()
            .map(|(i, p)| (p.to_string(), i as u32)),
        )
    }

    fn names(t: &Tree<u32>) -> Vec<String> {
        t.visible()
            .iter()
            .map(|&i| {
                let n = t.node(i);
                format!(
                    "{}{}{}",
                    "  ".repeat(n.depth),
                    n.name,
                    if n.is_dir() { "/" } else { "" }
                )
            })
            .collect()
    }

    fn at(t: &Tree<u32>) -> String {
        t.node(t.current().unwrap()).path.clone()
    }

    #[test]
    fn dirs_first_all_expanded() {
        let t = tree();
        assert_eq!(
            names(&t),
            [
                "docs/",
                "  a.md",
                "src/",
                "  ui/",
                "    app.rs",
                "    Theme.rs",
                "  main.rs",
                "build.rs",
                "README.md"
            ]
        );
    }

    #[test]
    fn hjkl_semantics() {
        let mut t = tree();
        t.move_by(4);
        assert_eq!(at(&t), "src/ui/app.rs");
        // h: курсор на родителя, родитель свёрнут.
        t.leave();
        assert_eq!(at(&t), "src/ui");
        assert_eq!(names(&t)[3], "  ui/");
        assert_eq!(names(&t)[4], "  main.rs");
        // l: раскрыть и войти.
        t.enter();
        assert_eq!(at(&t), "src/ui/app.rs");
        // h на вложенной папке сворачивает её родителя.
        t.leave();
        t.leave();
        assert_eq!(at(&t), "src");
        assert_eq!(
            names(&t),
            ["docs/", "  a.md", "src/", "build.rs", "README.md"]
        );
        // На верхнем уровне h на раскрытой папке сворачивает её саму.
        t.first();
        t.leave();
        assert_eq!(at(&t), "docs");
        assert_eq!(names(&t), ["docs/", "src/", "build.rs", "README.md"]);
        // Пробел на папке раскрывает и сворачивает.
        t.toggle();
        assert_eq!(names(&t)[1], "  a.md");
        t.toggle();
        assert_eq!(names(&t)[1], "src/");
        // l на файле ничего не делает, h на файле верхнего уровня тоже.
        t.last();
        assert_eq!(at(&t), "README.md");
        t.enter();
        t.leave();
        assert_eq!(at(&t), "README.md");
        // k/j не выходят за границы.
        t.move_by(10);
        assert_eq!(at(&t), "README.md");
        t.move_by(-10);
        assert_eq!(at(&t), "docs");
    }

    #[test]
    fn files_under_and_reveal() {
        let mut t = tree();
        let src = t.visible()[2];
        let files: Vec<String> = t
            .files_under(src)
            .iter()
            .map(|&i| t.node(i).path.clone())
            .collect();
        assert_eq!(files, ["src/ui/app.rs", "src/ui/Theme.rs", "src/main.rs"]);
        t.move_by(3);
        t.leave();
        t.leave();
        assert!(t.reveal("src/ui/Theme.rs"));
        assert_eq!(at(&t), "src/ui/Theme.rs");
        assert_eq!(t.all_files().len(), 6);
    }
}
