//! A minimal SVG document: what upstream's SVG export builds with the DOM
//! (`createElementNS`, `setAttribute`, `appendChild`, `prepend`,
//! `querySelector`), serialized as jsdom's `outerHTML` does (parse5's HTML
//! fragment serializer) and `serializeSvg` (`scene/export.ts`) post-processes
//! it.
//!
//! Nodes live in an arena; detached nodes are allowed, and appending a node
//! moves it, as in the DOM.

/// A node id in a [`SvgDocument`].
pub type NodeId = usize;

#[derive(Clone, Debug, PartialEq)]
enum NodeKind {
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
    Comment(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Node {
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

/// An SVG document under construction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgDocument {
    nodes: Vec<Node>,
}

impl SvgDocument {
    pub fn new() -> Self {
        Self::default()
    }

    fn push(&mut self, kind: NodeKind) -> NodeId {
        self.nodes.push(Node {
            kind,
            parent: None,
            children: Vec::new(),
        });
        self.nodes.len() - 1
    }

    /// `document.createElementNS(SVG_NS, tag)`.
    pub fn create_element(&mut self, tag: &str) -> NodeId {
        self.push(NodeKind::Element {
            tag: tag.to_owned(),
            attrs: Vec::new(),
        })
    }

    /// `document.createTextNode(text)`.
    pub fn create_text(&mut self, text: &str) -> NodeId {
        self.push(NodeKind::Text(text.to_owned()))
    }

    /// `document.createComment(text)`.
    pub fn create_comment(&mut self, text: &str) -> NodeId {
        self.push(NodeKind::Comment(text.to_owned()))
    }

    /// `element.setAttribute(name, value)`: an existing attribute keeps its
    /// position.
    pub fn set_attr(&mut self, id: NodeId, name: &str, value: impl Into<String>) {
        let value = value.into();
        if let NodeKind::Element { attrs, .. } = &mut self.nodes[id].kind {
            if let Some(a) = attrs.iter_mut().find(|(k, _)| k == name) {
                a.1 = value;
            } else {
                attrs.push((name.to_owned(), value));
            }
        }
    }

    /// `element.getAttribute(name)`.
    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    /// The tag name of an element (`nodeName`).
    pub fn tag(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { tag, .. } => Some(tag),
            _ => None,
        }
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }

    fn detach(&mut self, child: NodeId) {
        if let Some(p) = self.nodes[child].parent.take() {
            self.nodes[p].children.retain(|&c| c != child);
        }
    }

    /// `parent.appendChild(child)`.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }

    /// `parent.prepend(child)`.
    pub fn prepend(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.insert(0, child);
    }

    /// `parent.removeChild(child)` for every child.
    pub fn clear_children(&mut self, parent: NodeId) {
        for c in std::mem::take(&mut self.nodes[parent].children) {
            self.nodes[c].parent = None;
        }
    }

    /// `element.textContent = text`.
    pub fn set_text(&mut self, id: NodeId, text: &str) {
        self.clear_children(id);
        if !text.is_empty() {
            let t = self.create_text(text);
            self.append(id, t);
        }
    }

    /// The first descendant (preorder) matching `pred`, as `querySelector`.
    fn query(&self, root: NodeId, pred: &dyn Fn(NodeId) -> bool) -> Option<NodeId> {
        let mut stack: Vec<NodeId> = self.nodes[root].children.iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            if pred(n) {
                return Some(n);
            }
            stack.extend(self.nodes[n].children.iter().rev().copied());
        }
        None
    }

    /// `root.querySelector("#id")`.
    pub fn query_id(&self, root: NodeId, id: &str) -> Option<NodeId> {
        self.query(root, &|n| self.attr(n, "id") == Some(id))
    }

    /// `root.querySelector(tag)`.
    pub fn query_tag(&self, root: NodeId, tag: &str) -> Option<NodeId> {
        self.query(root, &|n| self.tag(n) == Some(tag))
    }

    /// `serializeSvg(node)` (`scene/export.ts`): jsdom's `outerHTML`, with
    /// `&nbsp;` replaced by `&#160;`.
    pub fn serialize(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.serialize_into(id, &mut out);
        out
    }

    fn serialize_into(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].kind {
            NodeKind::Element { tag, attrs } => {
                out.push('<');
                out.push_str(tag);
                for (k, v) in attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    escape_into(v, out, true);
                    out.push('"');
                }
                out.push('>');
                for &c in &self.nodes[id].children {
                    self.serialize_into(c, out);
                }
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            NodeKind::Text(t) => escape_into(t, out, false),
            NodeKind::Comment(c) => {
                out.push_str("<!--");
                out.push_str(c);
                out.push_str("-->");
            }
        }
    }
}

/// parse5's `escapeAttribute` (`&`, `"`, NBSP) / `escapeText` (`&`, `<`,
/// `>`, NBSP), with NBSP written as `&#160;` (`serializeSvg`).
fn escape_into(s: &str, out: &mut String, attribute: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&#160;"),
            '"' if attribute => out.push_str("&quot;"),
            '<' if !attribute => out.push_str("&lt;"),
            '>' if !attribute => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_jsdom() {
        // expected output from jsdom 22 (`outerHTML`)
        let mut d = SvgDocument::new();
        let svg = d.create_element("svg");
        let g = d.create_element("g");
        d.set_attr(g, "clip-path", "url(#a)");
        d.set_attr(g, "x", "1<2>\u{a0}&\"");
        let t = d.create_element("text");
        d.set_text(t, "a<b>&\u{a0}\"");
        d.append(g, t);
        d.append(svg, g);
        let c = d.create_comment(" hi ");
        d.append(svg, c);
        assert_eq!(
            d.serialize(svg),
            "<svg><g clip-path=\"url(#a)\" x=\"1<2>&#160;&amp;&quot;\"><text>a&lt;b&gt;&amp;&#160;\"</text></g><!-- hi --></svg>"
        );
    }
}
