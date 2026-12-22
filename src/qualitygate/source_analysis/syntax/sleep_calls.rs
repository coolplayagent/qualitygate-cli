//! Added-test sleep review. Check literal command or call targets, including
//! selected standard imports. Do not descend into dynamic dispatch or expand macros.
use super::{review::View, ts_literal, ts_member};
use crate::source_analysis::{
    go_bindings::{self, Go},
    java_bindings::Java,
    language_shell,
    typescript_bindings::{TypeScript, ts_binding_pattern, ts_binding_scope, ts_pattern},
};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

pub(crate) fn kinds(language: &str) -> Result<&'static [&'static str]> {
    Ok(match language {
        "shell" => &["command", "function_definition"],
        "rust" => &[
            "call_expression",
            "function_item",
            "let_declaration",
            "parameter",
            "closure_parameters",
            "use_declaration",
            "mod_item",
        ],
        "c" | "cpp" => &[
            "call_expression",
            "function_definition",
            "init_declarator",
            "parameter_declaration",
            "namespace_alias_definition",
        ],
        "java" => Java::KINDS,
        "typescript" => TypeScript::CALL_KINDS,
        "go" => Go::KINDS,
        _ => anyhow::bail!("Unsupported sleep syntax: {language}"),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Function,
    Namespace,
    Bun,
    Other,
}

#[derive(Default)]
struct Names<'a>(BTreeMap<(usize, &'a str), BTreeMap<usize, Role>>);

impl<'a> Names<'a> {
    fn bind(&mut self, scope: Node<'_>, name: &'a str, from: usize, role: Role) {
        self.0
            .entry((scope.id(), name))
            .or_default()
            .insert(from, role);
    }

    fn lookup(&self, view: &View<'a>, call: Node<'a>, name: &str) -> Result<Option<Role>> {
        let mut parent = call.parent();
        while let Some(scope) = parent {
            view.charge()?;
            if let Some((_, role)) = self
                .0
                .get(&(scope.id(), name))
                .and_then(|items| items.range(..=call.start_byte()).next_back())
            {
                return Ok(Some(*role));
            }
            parent = scope.parent();
        }
        Ok(None)
    }

    fn direct(&self, view: &View<'a>, call: Node<'a>, name: &'a str) -> Result<bool> {
        Ok(self
            .lookup(view, call, name)?
            .map_or_else(|| direct(name), |role| role == Role::Function))
    }
}

fn direct(name: &str) -> bool {
    matches!(name, "sleep" | "usleep" | "nanosleep" | "Sleep")
}

pub(crate) struct Calls<'a> {
    language: &'static str,
    names: Names<'a>,
    java: Option<Java>,
    go: BTreeSet<usize>,
}

impl<'a> Calls<'a> {
    pub(crate) fn new(language: &'static str, view: &View<'a>) -> Result<Self> {
        let mut result = Self {
            language,
            names: Names::default(),
            java: None,
            go: BTreeSet::new(),
        };
        if language == "go" {
            result.go = go_bindings::sleep_calls(view)?;
            return Ok(result);
        }
        if language == "java" {
            result.java = Some(Java::new(view)?);
        }
        let mut commonjs = Vec::new();
        for &node in &view.nodes {
            view.charge()?;
            match language {
                "java" => result.names.java_binding(view, node)?,
                "typescript" => {
                    result.names.ts_binding(view, node)?;
                    if node.kind() == "variable_declarator"
                        && let Some(value) = node.child_by_field_name("value")
                        && let Some((module, member)) = super::ts_require(value, view.bytes)
                        && matches!(module, "node:timers/promises" | "timers/promises" | "bun")
                    {
                        commonjs.push((node, module, member));
                    }
                }
                "rust" => result.names.rust_binding(view, node)?,
                "c" | "cpp" => result.names.native_binding(view, node)?,
                "shell" if node.kind() == "function_definition" => {
                    if let (Some(name), Some(root)) = (
                        node.child_by_field_name("name"),
                        view.ancestor(node, &["program"])?,
                    ) {
                        result
                            .names
                            .bind(root, view.text(name), node.start_byte(), Role::Other);
                    }
                }
                _ => {}
            }
        }
        // Resolve require after every lexical declaration has been indexed.
        for (node, module, member) in commonjs {
            if result.names.lookup(view, node, "require")?.is_some() {
                continue;
            }
            let Some(pattern) = ts_binding_pattern(node) else {
                continue;
            };
            let Some(scope) = ts_binding_scope(view, node)? else {
                continue;
            };
            for name in ts_pattern(view, pattern)? {
                let key = if pattern == name {
                    member
                } else if member.is_none() {
                    let Some(key) = super::ts_destructured_key(pattern, name, view.bytes) else {
                        continue;
                    };
                    Some(key)
                } else {
                    continue;
                };
                result
                    .names
                    .bind(scope, view.text(name), 0, timer_role(module, key));
            }
        }
        Ok(result)
    }

    pub(crate) fn matches(&self, view: &View<'a>, node: Node<'a>) -> Result<bool> {
        match (self.language, node.kind()) {
            ("go", "call_expression") => Ok(self.go.contains(&node.id())),
            ("shell", "command") => self.names.shell_call(view, node),
            ("java", "method_invocation") => self.java_call(view, node),
            ("typescript", "call_expression")
                if !node
                    .child_by_field_name("arguments")
                    .is_some_and(|a| a.kind() == "arguments") =>
            {
                Ok(false)
            }
            (language, "call_expression") => {
                let Some(function) = node.child_by_field_name("function") else {
                    return Ok(false);
                };
                let function = view.unparen(function)?;
                if function.kind() == "identifier" {
                    return self.names.direct(view, node, view.text(function));
                }
                match language {
                    "typescript" => self.names.ts_call(view, node, function),
                    "rust" => self.names.rust_call(view, node, function),
                    "c" | "cpp" => self.names.native_call(view, node, function),
                    _ => Ok(false),
                }
            }
            _ => Ok(false),
        }
    }

    fn java_call(&self, view: &View<'a>, node: Node<'a>) -> Result<bool> {
        let name = view.text(
            node.child_by_field_name("name")
                .context("Missing Java method name")?,
        );
        if !direct(name) {
            return Ok(false);
        }
        let Some(receiver) = node.child_by_field_name("object") else {
            return self.names.direct(view, node, name);
        };
        if name != "sleep" {
            return Ok(false);
        }
        let receiver = view.unparen(receiver)?;
        let owners = self.java.as_ref().context("Missing Java bindings")?;
        Ok(owners.standard_owner(view, receiver, "Thread")? || owners.time_unit(view, receiver)?)
    }
}

fn timer_role(module: &str, member: Option<&str>) -> Role {
    match (module, member) {
        ("node:timers/promises" | "timers/promises", Some("setTimeout"))
        | ("bun", Some("sleep" | "sleepSync")) => Role::Function,
        ("node:timers/promises" | "timers/promises", None) => Role::Namespace,
        ("bun", None) => Role::Bun,
        _ => Role::Other,
    }
}

impl<'a> Names<'a> {
    fn java_binding(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        if node.kind() == "import_declaration" {
            if let [path] = view.children(node)?.as_slice()
                && let Some(short) = path.child_by_field_name("name")
                && let Some(root) = node.parent()
            {
                let name = view.text(short);
                if direct(name) {
                    let role = match view.text(*path) {
                        "java.lang.Thread.sleep" => Role::Function,
                        _ => Role::Other,
                    };
                    self.bind(root, name, 0, role);
                }
            }
        } else if matches!(
            node.kind(),
            "method_declaration" | "class_declaration" | "formal_parameter" | "variable_declarator"
        ) && let Some(name) = node.child_by_field_name("name")
            && direct(view.text(name))
            && let Some(owner) = view.ancestor(
                node,
                &["method_declaration", "class_body", "block", "program"],
            )?
        {
            self.bind(
                owner,
                view.text(name),
                if owner.kind() == "block" {
                    name.start_byte()
                } else {
                    0
                },
                Role::Other,
            );
        }
        Ok(())
    }

    fn shell_call(&self, view: &View<'a>, node: Node<'a>) -> Result<bool> {
        let Some(name) = node.child_by_field_name("name") else {
            return Ok(false);
        };
        let Some(command) = language_shell::literal(name, view)? else {
            return Ok(false);
        };
        if command == "command" {
            let mut cursor = node.walk();
            for arg in node.children_by_field_name("argument", &mut cursor) {
                view.charge()?;
                let Some(word) = language_shell::literal(arg, view)? else {
                    return Ok(false);
                };
                if !matches!(word.as_str(), "-p" | "--") {
                    return Ok(direct(word.rsplit('/').next().unwrap_or("")));
                }
            }
        }
        let Some(simple) = command.rsplit('/').next().filter(|s| direct(s)) else {
            return Ok(false);
        };
        Ok(command.contains('/') || self.lookup(view, node, simple)?.is_none())
    }

    fn ts_binding(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        if matches!(
            node.kind(),
            "import_clause" | "import_specifier" | "namespace_import" | "import_require_clause"
        ) {
            let Some(import) = view.ancestor(node, &["import_statement"])? else {
                return Ok(());
            };
            if node.child(0).is_some_and(|n| n.kind() == "type")
                || import
                    .children(&mut import.walk())
                    .any(|n| n.kind() == "type")
            {
                return Ok(());
            }
            let Some(root) = import.parent() else {
                return Ok(());
            };
            let local = if node.kind() == "import_specifier" {
                ts_binding_pattern(node)
            } else {
                view.children(node)?
                    .into_iter()
                    .find(|n| n.kind() == "identifier")
            };
            if let Some(local) = local {
                let module = import
                    .child_by_field_name("source")
                    .or_else(|| node.child_by_field_name("source"))
                    .and_then(|n| ts_literal(n, view.bytes));
                let original = node
                    .child_by_field_name("name")
                    .and_then(|n| super::ts_property(n, view.bytes));
                let role = module.map_or(Role::Other, |module| timer_role(module, original));
                self.bind(root, view.text(local), 0, role);
            }
        } else if let Some(pattern) = ts_binding_pattern(node)
            && let Some(scope) = ts_binding_scope(view, node)?
        {
            for name in ts_pattern(view, pattern)? {
                self.bind(scope, view.text(name), 0, Role::Other);
            }
        }
        Ok(())
    }

    fn ts_call(&self, view: &View<'a>, node: Node<'a>, callee: Node<'a>) -> Result<bool> {
        let Some((owner, member)) = ts_member(callee, view.bytes) else {
            return Ok(false);
        };
        let owner = view.unparen(owner)?;
        if owner.kind() != "identifier" {
            return Ok(false);
        }
        let name = view.text(owner);
        let binding = self.lookup(view, node, name)?;
        Ok(match (name, member) {
            (_, "sleep" | "sleepSync") if binding == Some(Role::Bun) => true,
            ("Bun", "sleep" | "sleepSync") | ("Deno", "sleep") | ("globalThis", "sleep") => {
                binding.is_none()
            }
            (_, "setTimeout") => binding == Some(Role::Namespace),
            _ => false,
        })
    }
}

impl<'a> Names<'a> {
    fn native_binding(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let (scopes, from) = match node.kind() {
            "namespace_alias_definition" => {
                if let [name, namespace] = view.children(node)?.as_slice()
                    && let Some(scope) = node.parent()
                {
                    self.bind(
                        scope,
                        view.text(*name),
                        node.end_byte(),
                        if view.text(*namespace) == "std::this_thread" {
                            Role::Namespace
                        } else {
                            Role::Other
                        },
                    );
                }
                return Ok(());
            }
            "function_definition" => (
                &[
                    "translation_unit",
                    "namespace_definition",
                    "class_specifier",
                ][..],
                0,
            ),
            "parameter_declaration" => (&["function_definition", "lambda_expression"][..], 0),
            "init_declarator" => (
                &["compound_statement", "translation_unit"][..],
                node.end_byte(),
            ),
            _ => return Ok(()),
        };
        let Some(mut name) = node.child_by_field_name("declarator") else {
            return Ok(());
        };
        while name.kind() != "identifier" {
            view.charge()?;
            let Some(nested) = name
                .child_by_field_name("declarator")
                .or_else(|| name.named_child(0))
            else {
                return Ok(());
            };
            name = nested;
        }
        if let Some(owner) = view.ancestor(node, scopes)? {
            self.bind(owner, view.text(name), from, Role::Other);
        }
        Ok(())
    }

    fn native_call(&self, view: &View<'a>, call: Node<'a>, mut function: Node<'a>) -> Result<bool> {
        let mut names = Vec::new();
        let mut absolute = false;
        while function.kind() == "qualified_identifier" {
            view.charge()?;
            if let Some(part) = function.child_by_field_name("scope") {
                names.push(view.text(part));
            } else {
                absolute = true;
            }
            function = function
                .child_by_field_name("name")
                .context("Missing C++ qualified name")?;
        }
        if function.kind() != "identifier" {
            return Ok(false);
        }
        let name = view.text(function);
        Ok(match names.as_slice() {
            [] => absolute && direct(name),
            ["std", "this_thread"] => matches!(name, "sleep_for" | "sleep_until"),
            [alias] if matches!(name, "sleep_for" | "sleep_until") => {
                *alias == "this_thread" || self.lookup(view, call, alias)? == Some(Role::Namespace)
            }
            _ => false,
        })
    }

    fn rust_binding(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let (owner, pattern, from) = match node.kind() {
            "use_declaration" => {
                if let (Some(owner), Some(item)) =
                    (node.parent(), node.child_by_field_name("argument"))
                {
                    self.rust_use(view, owner, item)?;
                }
                return Ok(());
            }
            "mod_item" | "function_item" => (node.parent(), node.child_by_field_name("name"), 0),
            "let_declaration" => (
                node.parent(),
                node.child_by_field_name("pattern"),
                node.end_byte(),
            ),
            "parameter" => (
                view.ancestor(node, &["function_item", "closure_expression"])?,
                node.child_by_field_name("pattern"),
                0,
            ),
            "closure_parameters" => (node.parent(), Some(node), 0),
            _ => return Ok(()),
        };
        if let (Some(scope), Some(pattern)) = (owner, pattern) {
            let mut pending = vec![pattern];
            while let Some(item) = pending.pop() {
                view.charge()?;
                match item.kind() {
                    "identifier" => self.bind(scope, view.text(item), from, Role::Other),
                    "closure_parameters" | "tuple_pattern" | "mut_pattern"
                    | "reference_pattern" => pending.extend(view.children(item)?),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    // Follow grouped use declarations iteratively. Keep at most the three
    // segments supported by the known standard and Tokio APIs.
    fn rust_use(&mut self, view: &View<'a>, scope: Node<'a>, root: Node<'a>) -> Result<()> {
        let mut pending = vec![(root, Vec::new())];
        while let Some((item, mut prefix)) = pending.pop() {
            view.charge()?;
            if item.kind() == "use_list" {
                for branch in view.children(item)? {
                    pending.push((branch, prefix.clone()));
                }
                continue;
            }
            let path = item
                .child_by_field_name("path")
                .filter(|_| matches!(item.kind(), "use_as_clause" | "scoped_use_list"))
                .unwrap_or(item);
            let parts = rust_path(view, path)?;
            if parts.as_slice() != ["self"] {
                prefix.extend(parts);
                prefix.truncate(4);
            }
            if let Some(list) = item.child_by_field_name("list") {
                pending.push((list, prefix));
                continue;
            }
            let Some(name) = item
                .child_by_field_name("alias")
                .map(|n| view.text(n))
                .or_else(|| prefix.last().copied())
            else {
                continue;
            };
            let role = match prefix.as_slice() {
                ["std", "thread"] | ["tokio", "time"] | ["async_std", "task"] => Role::Namespace,
                ["std", "thread", "sleep"]
                | ["tokio", "time", "sleep" | "sleep_until"]
                | ["async_std", "task", "sleep"] => Role::Function,
                _ => Role::Other,
            };
            self.bind(scope, name, 0, role);
        }
        Ok(())
    }

    fn rust_call(&self, view: &View<'a>, call: Node<'a>, function: Node<'a>) -> Result<bool> {
        let parts = rust_path(view, function)?;
        Ok(match parts.as_slice() {
            [root @ "std", "thread", "sleep"]
            | [root @ "tokio", "time", "sleep" | "sleep_until"]
            | [root @ "async_std", "task", "sleep"] => self.lookup(view, call, root)?.is_none(),
            [alias, "sleep" | "sleep_until"] => self
                .lookup(view, call, alias)?
                .map_or(*alias == "thread", |role| role == Role::Namespace),
            _ => false,
        })
    }
}

fn rust_path<'a>(view: &View<'a>, mut node: Node<'a>) -> Result<Vec<&'a str>> {
    let mut parts = Vec::new();
    while node.kind() == "scoped_identifier" {
        view.charge()?;
        parts.push(
            view.text(
                node.child_by_field_name("name")
                    .context("Missing Rust name")?,
            ),
        );
        let Some(prefix) = node.child_by_field_name("path") else {
            parts.reverse();
            return Ok(parts);
        };
        node = prefix;
    }
    parts.push(view.text(node));
    parts.reverse();
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_analysis::syntax::review;
    use std::time::{Duration, Instant};

    fn runs(language: &'static str, src: &str, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let bytes = src.as_bytes();
        let tree = review::parse(bytes, language, "unit", deadline)
            .unwrap_or_else(|e| panic!("{src} {e}"));
        let view = View::for_kinds(
            &tree,
            bytes,
            &BTreeSet::new(),
            deadline,
            0,
            kinds(language).unwrap(),
        )
        .unwrap();
        let calls = Calls::new(language, &view).unwrap();
        let got = view
            .nodes
            .iter()
            .filter(|n| calls.matches(&view, **n).unwrap())
            .map(|n| view.text(*n))
            .collect::<Vec<_>>();
        assert_eq!(got.len(), expected, "{src}: {got:?}");
    }

    #[test]
    fn java_timer_receivers_and_imported_constants_obey_their_own_scopes() {
        for (source, count) in [
            (
                "import static java.util.concurrent.TimeUnit.SECONDS; class T { void f() { SECONDS.sleep(3); } }",
                1,
            ),
            (
                "import static java.util.concurrent.TimeUnit.SECONDS; class T { void f(Clock SECONDS) { SECONDS.sleep(3); } void g() {SECONDS.sleep(1);} }",
                1,
            ),
            (
                "import static java.util.concurrent.TimeUnit.HOURS; class T { void f() { use(HOURS -> HOURS.sleep(1)); HOURS.sleep(1); } }",
                1,
            ),
            (
                "import static mock.TimeUnit.SECONDS; class T { void f() { SECONDS.sleep(3); } }",
                0,
            ),
            (
                "class T { void f(Api java) { java.util.concurrent.TimeUnit.DAYS.sleep(3); } }",
                0,
            ),
            (
                "class T { void f() { use(TimeUnit -> TimeUnit.SECONDS.sleep(1)); TimeUnit.SECONDS.sleep(1); } }",
                1,
            ),
            (
                "class T { void f() { for (Clock TimeUnit : clocks) { TimeUnit.SECONDS.sleep(1); } TimeUnit.HOURS.sleep(1); } }",
                1,
            ),
            (
                "import java.util.concurrent.TimeUnit; class T { void f() { java . util . concurrent . TimeUnit . DAYS.sleep(2); } }",
                1,
            ),
            (
                "class T { void f() { TimeUnit.UNKNOWN.sleep(2); DAYS.sleep(1); } }",
                0,
            ),
        ] {
            runs("java", source, count);
        }
    }

    #[test]
    fn sleep_targets_use_executable_nodes_and_local_owners() {
        for (source, count) in [
            (
                "import java.util.concurrent.TimeUnit; class T { void f(){ TimeUnit.SECONDS.sleep(2); Thread.sleep(10); } }",
                2,
            ),
            (
                "import my.TimeUnit; class T { void f(){ TimeUnit.DAYS.sleep(2); } }",
                0,
            ),
            (
                "class T { void f(){ java.util.concurrent.TimeUnit.MILLISECONDS.sleep(t); obj.sleep(1); } }",
                1,
            ),
            (
                "class T { void sleep(int n){} void f(){ sleep(1); Thread.yield(); } }",
                0,
            ),
            (
                "import static java.lang.Thread.sleep; class T { void f(){ sleep(3); } }",
                1,
            ),
            (
                "import static project.Helper.sleep; class T { void f(){ sleep(3); } }",
                0,
            ),
            (
                "class T {void f(){ Thread.sleep /*pause*/ (1); { Clock Thread = fake; Thread.sleep(2); } }}",
                1,
            ),
            (
                "class Thread { void sleep(int n){} } class T { void f(){ Thread.sleep(3); } }",
                0,
            ),
        ] {
            runs("java", source, count);
        }
        for (source, count) in [
            ("import . \"time\"\nfunc f(){ Sleep(2) }", 1),
            ("import time \"my/clock\"\nfunc f(){ time.Sleep(1) }", 0),
            (
                "import t \"time\"\nfunc f(){ t.Sleep(1); t:=mock(); t.Sleep(2); time.Sleep(2) }",
                1,
            ),
            (
                "import _ \"time\"\nfunc f(){ time.Sleep(1); other.Sleep(1) }",
                0,
            ),
            ("func sleep(n int){}\nfunc f(){sleep(2)}", 0),
            ("func f(){ time.Sleep(1); nanosleep(2); usleep(3) }", 3),
        ] {
            runs("go", source, count);
        }
    }

    #[test]
    fn script_bindings_and_literal_commands_preserve_references() {
        for (source, count) in [
            (
                "import * as timers from 'timers/promises'; timers.setTimeout(1); fake.setTimeout(2);",
                1,
            ),
            (
                "import {sleep as delay} from 'bun'; delay(40); function f(delay:Fn){delay(1)}",
                1,
            ),
            ("import {sleep} from 'local'; sleep(42);", 0),
            (
                "const { setTimeout: wait }=require('node:timers/promises');wait(5);",
                1,
            ),
            (
                "const timers = require('timers/promises'); timers['setTimeout'](1);",
                1,
            ),
            (
                "const wait = require('bun').sleep;wait(1);function local(wait){wait(2)}",
                1,
            ),
            (
                "const {['setTimeout']: delay}=require('timers/promises'); delay(3);",
                1,
            ),
            ("const {sleep}=require('local'); sleep(1);", 0),
            (
                "function f(require){const {setTimeout: wait}=require('node:timers/promises');wait(5)}",
                0,
            ),
            ("const fn=require('local').sleep; fn(3);", 0),
            (
                "const {setTimeout: wait}=require('node:timers');wait(3);",
                0,
            ),
            (
                "const t = require('timers/promises'); t.setTimeout`not a normal call`;",
                0,
            ),
            ("import type {sleep} from 'types'; sleep(42);", 1),
            ("import sleep from 'local'; sleep(1);", 0),
            ("const sleep = fn; sleep(1); some.sleep(1);", 0),
            ("function sleep(t){} sleep(30);", 0),
            (
                "Bun['sleep'](1); Deno.sleep(3); function f(Bun){ Bun.sleep(1) }",
                2,
            ),
            (
                "function f(){ (sleep)(1); } globalThis?.sleep(1); custom.clock.sleep(10);",
                2,
            ),
        ] {
            runs("typescript", source, count);
        }
        for (source, count) in [
            ("echo 'sleep 2'\nsleep 1\n$(/bin/sleep 1)\n", 2),
            (
                "command -v sleep\ncommand -p -- sleep 3\ncommand sleep 1\n",
                2,
            ),
            (
                "sleep() { echo \"$@\"; }\nsleep 2\ncommand sleep 2\n/usr/bin/sleep 1\n",
                2,
            ),
            ("$cmd 5\ncommand $program 4\n\"sle\"ep 5\n", 1),
        ] {
            runs("shell", source, count);
        }
    }

    #[test]
    fn rust_and_native_calls_are_distinct_from_declarations_and_member_access() {
        for (source, count) in [
            (
                "use std::thread::{self,sleep as wait}; fn test(){wait(d); thread::sleep(d);}",
                2,
            ),
            (
                "use std::{thread as t}; use tokio::time::sleep as later; fn f(){ t::sleep(d); later(d); }",
                2,
            ),
            (
                "use local::sleep; fn f(){ sleep(d); async_std::task::sleep(d); }",
                1,
            ),
            (
                "fn f(){std::thread::sleep(d); tokio::time::sleep_until(t); x.sleep(1); }",
                2,
            ),
            ("fn f(){ let sleep=mock; sleep(d); } fn g(){ sleep(d); }", 1),
            (
                "fn f(){ let fun = |sleep| sleep(1); let (a, sleep) = callbacks; sleep(3); }",
                0,
            ),
            (
                "fn sleep(d:Dur) {} fn g(){ sleep(d); } mod std{} fn h(){std::thread::sleep(d);}",
                0,
            ),
        ] {
            runs("rust", source, count);
        }
        for (source, count) in [
            (
                "void f(){::sleep(1); ::usleep(1); std::this_thread::sleep_until(t); obj.sleep(1);}",
                3,
            ),
            (
                "namespace t=std::this_thread; void f(){t::sleep_for(d); mock::sleep_for(d);}",
                1,
            ),
            ("void f(){ auto sleep = [](){}; sleep(); }", 0),
            ("void sleep(int n){} void f(){sleep(2);}", 0),
        ] {
            runs("cpp", source, count);
        }
        runs(
            "c",
            "extern void sleep(int); void f(void (*sleep)(int)){ sleep(1); } void g(){ nanosleep(1,2); }",
            1,
        );
        assert!(kinds("unknown").is_err());
    }
}
