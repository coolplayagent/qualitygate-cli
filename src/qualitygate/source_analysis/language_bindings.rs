//! Earliest declaration visible for each (name, scope) in one syntax tree.
use super::syntax::review::View;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

/// For presence checks the earliest declaration of a name in a scope
/// subsumes all later declarations in that same scope. A use only needs to
/// look at its ancestors, never declarations in unrelated functions.
#[derive(Default)]
pub(crate) struct Bindings {
    names: BTreeMap<String, BTreeMap<usize, usize>>,
    declarations: BTreeSet<usize>,
}
impl Bindings {
    pub(crate) fn add(&mut self, view: &View<'_>, name: Node<'_>, scope: Node<'_>, from: usize) {
        self.names
            .entry(view.text(name).into())
            .or_default()
            .entry(scope.id())
            .and_modify(|first| *first = (*first).min(from))
            .or_insert(from);
        self.mark_declaration(name);
    }

    pub(crate) fn mark_declaration(&mut self, node: Node<'_>) {
        self.declarations.insert(node.id());
    }

    pub(crate) fn is_declaration(&self, node: Node<'_>) -> bool {
        self.declarations.contains(&node.id())
    }

    pub(crate) fn shadows(
        &self,
        view: &View<'_>,
        name: &str,
        reference: Node<'_>,
        boundary: Option<Node<'_>>,
    ) -> Result<bool> {
        let Some(scopes) = self.names.get(name) else {
            return Ok(false);
        };
        let mut current = reference.parent();
        while let Some(scope) = current {
            view.charge()?;
            if scopes
                .get(&scope.id())
                .is_some_and(|&from| from <= reference.start_byte())
            {
                return Ok(true);
            }
            if Some(scope) == boundary {
                break;
            }
            current = scope.parent();
        }
        Ok(false)
    }
}
