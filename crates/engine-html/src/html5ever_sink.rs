use crate::{Document, ElementData, NodeId, NodeKind};
use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{namespace_url, parse_document, Attribute, ExpandedName, ParseOpts, QualName};
use std::borrow::Cow;
use std::cell::RefCell;

const MAX_DOM_DEPTH: usize = 511;

struct ArenaSink {
    doc: RefCell<Document>,
    names: RefCell<Vec<Box<QualName>>>,
}

impl ArenaSink {
    fn new() -> Self {
        let doc = Document::new();
        let root_name = Box::new(QualName::new(
            None,
            html5ever::ns!(),
            html5ever::local_name!(""),
        ));
        Self {
            doc: RefCell::new(doc),
            names: RefCell::new(vec![root_name]),
        }
    }

    fn alloc_node(&self, kind: NodeKind, qname: QualName) -> NodeId {
        let mut doc = self.doc.borrow_mut();
        let mut names = self.names.borrow_mut();
        let id = doc.nodes.len();
        doc.nodes.push(crate::Node {
            id,
            parent: None,
            children: Vec::new(),
            kind,
        });
        names.push(Box::new(qname));
        id
    }

    fn depth_of(&self, mut id: NodeId) -> usize {
        let doc = self.doc.borrow();
        let mut d = 0usize;
        while let Some(p) = doc.nodes[id].parent {
            d += 1;
            id = p;
            if d > MAX_DOM_DEPTH {
                break;
            }
        }
        d
    }

    fn attach_child(&self, mut parent: NodeId, child: NodeId) {
        if parent == child {
            return;
        }
        if self.depth_of(parent) >= MAX_DOM_DEPTH {
            let doc = self.doc.borrow();
            if let Some(p) = doc.nodes[parent].parent {
                parent = p;
            }
        }
        let mut doc = self.doc.borrow_mut();
        if let Some(old_p) = doc.nodes[child].parent {
            doc.nodes[old_p].children.retain(|&c| c != child);
        }
        doc.nodes[child].parent = Some(parent);
        doc.nodes[parent].children.push(child);
    }
}

impl TreeSink for ArenaSink {
    type Handle = NodeId;
    type Output = Document;
    type ElemName<'a> = ExpandedName<'a> where Self: 'a;

    fn finish(self) -> Self::Output {
        self.doc.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Self::Handle {
        0
    }

    fn elem_name<'a>(&'a self, target: &'a Self::Handle) -> Self::ElemName<'a> {
        // SAFETY: Each entry is heap-allocated in a `Box<QualName>` and never mutated or dropped
        // until `ArenaSink` itself is dropped, so the pointer remains valid for `'a`.
        let raw_ptr: *const QualName = {
            let names = self.names.borrow();
            &*names[*target] as *const QualName
        };
        unsafe { (*raw_ptr).expanded() }
    }

    fn create_element(
        &self,
        name: QualName,
        attrs: Vec<Attribute>,
        _flags: ElementFlags,
    ) -> Self::Handle {
        let tag = name.local.to_string().to_ascii_lowercase();
        let mapped_attrs: Vec<(String, String)> = attrs
            .into_iter()
            .map(|a| (a.name.local.to_string(), a.value.to_string()))
            .collect();
        self.alloc_node(
            NodeKind::Element(ElementData {
                tag,
                attrs: mapped_attrs,
            }),
            name,
        )
    }

    fn create_comment(&self, _text: StrTendril) -> Self::Handle {
        let qn = QualName::new(None, html5ever::ns!(), html5ever::local_name!(""));
        self.alloc_node(NodeKind::Text(String::new()), qn)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Self::Handle {
        let qn = QualName::new(None, html5ever::ns!(), html5ever::local_name!(""));
        self.alloc_node(NodeKind::Text(String::new()), qn)
    }

    fn append(&self, parent: &Self::Handle, child: NodeOrText<Self::Handle>) {
        match child {
            NodeOrText::AppendNode(id) => self.attach_child(*parent, id),
            NodeOrText::AppendText(text) => {
                let s = text.to_string();
                if s.is_empty() {
                    return;
                }
                {
                    let mut doc = self.doc.borrow_mut();
                    if let Some(&last_id) = doc.nodes[*parent].children.last() {
                        if let NodeKind::Text(prev) = &mut doc.nodes[last_id].kind {
                            prev.push_str(&s);
                            return;
                        }
                    }
                }
                let qn = QualName::new(None, html5ever::ns!(), html5ever::local_name!(""));
                let tid = self.alloc_node(NodeKind::Text(s), qn);
                self.attach_child(*parent, tid);
            }
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Self::Handle,
        prev_element: &Self::Handle,
        child: NodeOrText<Self::Handle>,
    ) {
        let parent = self.doc.borrow().nodes[*element].parent;
        if let Some(p) = parent {
            self.append_before_sibling(element, child);
            let _ = p;
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: StrTendril,
        _public_id: StrTendril,
        _system_id: StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &Self::Handle) -> Self::Handle {
        *target
    }

    fn same_node(&self, x: &Self::Handle, y: &Self::Handle) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Self::Handle, new_node: NodeOrText<Self::Handle>) {
        let Some(parent) = self.doc.borrow().nodes[*sibling].parent else {
            return;
        };
        let child_id = match new_node {
            NodeOrText::AppendNode(id) => id,
            NodeOrText::AppendText(t) => {
                let qn = QualName::new(None, html5ever::ns!(), html5ever::local_name!(""));
                self.alloc_node(NodeKind::Text(t.to_string()), qn)
            }
        };
        let mut doc = self.doc.borrow_mut();
        if let Some(old_p) = doc.nodes[child_id].parent {
            doc.nodes[old_p].children.retain(|&c| c != child_id);
        }
        doc.nodes[child_id].parent = Some(parent);
        if let Some(pos) = doc.nodes[parent].children.iter().position(|&c| c == *sibling) {
            doc.nodes[parent].children.insert(pos, child_id);
        } else {
            doc.nodes[parent].children.push(child_id);
        }
    }

    fn add_attrs_if_missing(&self, target: &Self::Handle, attrs: Vec<Attribute>) {
        let mut doc = self.doc.borrow_mut();
        if let NodeKind::Element(el) = &mut doc.nodes[*target].kind {
            for attr in attrs {
                let k = attr.name.local.to_string();
                if !el.attrs.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(&k)) {
                    el.attrs.push((k, attr.value.to_string()));
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Self::Handle) {
        let mut doc = self.doc.borrow_mut();
        if let Some(p) = doc.nodes[*target].parent.take() {
            doc.nodes[p].children.retain(|&c| c != *target);
        }
    }

    fn reparent_children(&self, node: &Self::Handle, new_parent: &Self::Handle) {
        let kids = {
            let mut doc = self.doc.borrow_mut();
            std::mem::take(&mut doc.nodes[*node].children)
        };
        for kid in kids {
            self.attach_child(*new_parent, kid);
        }
    }
}

/// #92 Parse HTML using WHATWG HTML5 spec-compliant `html5ever` directly into our arena `Document`.
pub fn parse_html_spec(input: &str) -> Document {
    parse_document(ArenaSink::new(), ParseOpts::default())
        .from_utf8()
        .one(input.as_bytes())
}
