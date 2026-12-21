//! Local event pairs for allocation, buffers, counters and API contracts.
//! Each function or lambda owns an independent pass in lexical order.
use super::{
    native_format,
    native_guards::Guards,
    native_records::Types,
    native_review::{
        Observation, Signal, Site, arguments, call_name, declarator, method, object, operand,
        operator,
    },
    syntax::review::View,
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};
use tree_sitter::{Node, Tree};

pub(crate) fn collect(
    tree: &Tree,
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<Vec<Site>> {
    let view = View::for_kinds(
        tree,
        bytes,
        lines,
        deadline,
        0,
        &[
            "function_definition",
            "lambda_expression",
            "sizeof_expression",
            "alignof_expression",
            "decltype",
            "noexcept_expression",
            "requires_expression",
            "struct_specifier",
            "class_specifier",
            "declaration",
            "parameter_declaration",
            "init_declarator",
            "assignment_expression",
            "update_expression",
            "binary_expression",
            "if_statement",
            "while_statement",
            "for_statement",
            "conditional_expression",
            "call_expression",
            "field_expression",
            "pointer_expression",
            "subscript_expression",
        ],
    )?;
    let mut types = Types::default();
    let mut sites = Vec::new();
    let mut scopes = vec![(bytes.len(), Flow::default())];
    let mut unevaluated_until = 0;
    for &node in &view.nodes {
        view.charge()?;
        if node.start_byte() < unevaluated_until {
            continue;
        }
        if matches!(
            node.kind(),
            "sizeof_expression"
                | "alignof_expression"
                | "decltype"
                | "noexcept_expression"
                | "requires_expression"
        ) {
            unevaluated_until = node.end_byte();
            continue;
        }
        while scopes.len() > 1
            && scopes
                .last()
                .is_some_and(|(end, _)| *end <= node.start_byte())
        {
            if let Some((_, flow)) = scopes.pop() {
                flow.finish(&view, &mut sites)?
            }
        }
        match node.kind() {
            "function_definition" | "lambda_expression" => {
                scopes.push((node.end_byte(), Flow::default()));
            }
            "struct_specifier" | "class_specifier" => types.record(&view, node)?,
            "declaration" | "parameter_declaration" => {
                types.declare(&view, node)?;
            }
            _ => scopes
                .last_mut()
                .context("Missing native scope")?
                .1
                .visit(&view, node, &types, &mut sites)?,
        }
    }
    for (_, flow) in scopes {
        flow.finish(&view, &mut sites)?
    }
    // Finalization (partial records, negative-only checks) can emit a site
    // after its enclosing statement. Restore stable source order.
    sites.sort_unstable_by_key(|s| (s.bytes.start, s.bytes.end, s.signal as usize));
    sites.dedup_by(|a, b| a.signal == b.signal && a.bytes == b.bytes);
    view.charge()?;
    Ok(sites)
}

struct Allocation<'a> {
    origin: Node<'a>,
    declaration: Option<usize>,
    first_access: bool,
    consumed: bool,
    pushed: bool,
    initialized: bool,
    fields: Option<Arc<BTreeSet<&'a str>>>,
    written: BTreeSet<&'a str>,
    last: Option<Node<'a>>,
}

impl Allocation<'_> {
    fn finish(self, view: &View<'_>, sites: &mut Vec<Site>) {
        if self.initialized || self.written.is_empty() {
            return;
        }
        let assigned = self.written.len();
        let declared = self.fields.as_ref().map(|fields| fields.len());
        if declared.map_or(self.pushed && assigned == 1, |total| assigned < total)
            && let Some(last) = self.last
            && let Some(mut site) = Site::pair(view, Signal::Partial, self.origin, last)
        {
            site.observation = Observation::Fields { assigned, declared };
            sites.push(site);
        }
    }
}

#[derive(Default)]
struct ResultUse<'a> {
    negative: Option<Node<'a>>,
    other: bool,
}

impl ResultUse<'_> {
    fn finish(self, view: &View<'_>, sites: &mut Vec<Site>) {
        if !self.other
            && let Some(test) = self.negative
            && view.changed(test.byte_range())
        {
            sites.push(Site::new(Signal::Tristate, test));
        }
    }
}

#[derive(Default)]
struct Timer<'a> {
    handler: Option<Node<'a>>,
    data: bool,
}

#[derive(Default)]
struct Flow<'a> {
    allocations: BTreeMap<&'a str, Allocation<'a>>,
    buffers: BTreeMap<&'a str, Node<'a>>,
    atomic_reads: BTreeMap<&'a str, Node<'a>>,
    timers: BTreeMap<&'a str, Timer<'a>>,
    results: BTreeMap<&'a str, ResultUse<'a>>,
    converted: BTreeMap<&'a str, Node<'a>>,
    raw: BTreeMap<&'a str, Node<'a>>,
    guards: Guards<'a>,
}

impl<'a> Flow<'a> {
    fn visit(
        &mut self,
        view: &View<'a>,
        node: Node<'a>,
        types: &Types<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        match node.kind() {
            "if_statement" | "conditional_expression" | "while_statement" | "for_statement" => {
                self.guards.observe(view, node)?
            }
            "binary_expression" => {
                self.guards.observe(view, node)?;
                if self.guards.unchecked_difference(view, node, types)? {
                    sites.push(Site::new(Signal::Subtraction, node));
                }
                self.compare_result(view, node, sites)?;
            }
            "update_expression" => {
                if let Some(arg) = node.child_by_field_name("argument") {
                    self.guards
                        .write(view, view.text(view.unparen(arg)?), node)?;
                }
            }
            "assignment_expression" | "init_declarator" => self.assign(view, node, types, sites)?,
            "field_expression" | "pointer_expression" | "subscript_expression" => {
                self.access(view, node, types, sites)?;
                if node.kind() == "field_expression" {
                    self.byte_order(view, node, sites)?;
                }
            }
            "call_expression" => self.call(view, node, types, sites)?,
            _ => (),
        }
        Ok(())
    }

    fn assign(
        &mut self,
        view: &View<'a>,
        node: Node<'a>,
        types: &Types<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        let (target, value) = if node.kind() == "init_declarator" {
            let Some(target) = declarator(view, node)? else {
                return Ok(());
            };
            (target, node.child_by_field_name("value"))
        } else {
            let Some(left) = node.child_by_field_name("left") else {
                return Ok(());
            };
            let target = view.unparen(left)?;
            if matches!(target.kind(), "identifier" | "field_expression") {
                self.guards.write(view, view.text(target), node)?;
            }
            if operator(view, node) != "=" {
                return Ok(());
            }
            (target, node.child_by_field_name("right"))
        };
        let Some(value) = value else { return Ok(()) };
        let value = operand(view, value)?;
        if !self.buffers.is_empty()
            && (target.kind() == "subscript_expression"
                || (target.kind() == "pointer_expression" && operator(view, target) == "*"))
            && nul(view.text(value))
            && let Some(base) = target.child_by_field_name("argument")
            && let Some(key) = buffer_base(view, base)?
        {
            self.buffers.remove(key);
        }
        if let Some(base) = target.child_by_field_name("argument")
            && let Some(key) = object(view, base)?
        {
            match target.kind() {
                "pointer_expression" if operator(view, target) == "*" => {
                    if let Some(alloc) = self.allocations.get_mut(key) {
                        alloc.initialized = true
                    }
                }
                "field_expression" => {
                    let Some(field) = target.child_by_field_name("field") else {
                        return Ok(());
                    };
                    let field = view.text(field);
                    if let Some(alloc) = self.allocations.get_mut(key)
                        && alloc
                            .fields
                            .as_ref()
                            .is_none_or(|names| names.contains(field))
                    {
                        alloc.written.insert(field);
                        if alloc.last.is_none() || view.changed(target.byte_range()) {
                            alloc.last = Some(target)
                        }
                    }
                    match field {
                        "handler" => self.timers.entry(key).or_default().handler = Some(target),
                        "data" => self.timers.entry(key).or_default().data = true,
                        _ => (),
                    }
                }
                _ => (),
            }
        }
        let Some(key) = object(view, target)? else {
            return Ok(());
        };
        if let Some(previous) = self.allocations.remove(key) {
            previous.finish(view, sites);
        }
        if let Some(previous) = self.results.remove(key) {
            previous.finish(view, sites);
        }
        self.buffers.remove(key);
        self.timers.remove(key);
        self.raw.remove(key);
        self.converted.remove(key);
        if node.kind() == "init_declarator" && unterminated_array(view, node, value)? {
            self.buffers.insert(key, node);
        }
        let Some(name) = call_name(view, value)? else {
            return Ok(());
        };
        match name {
            "alloc" | "malloc" | "calloc" | "realloc" | "aligned_alloc" | "strdup" | "strndup"
            | "kmalloc" | "kzalloc" | "palloc" | "pcalloc" | "ngx_palloc" | "ngx_pcalloc"
            | "array_push" | "ngx_array_push" => {
                self.allocations.insert(
                    key,
                    Allocation {
                        origin: value,
                        declaration: types
                            .get(key, target.start_byte())
                            .map(|decl| decl.name.id()),
                        first_access: true,
                        consumed: false,
                        pushed: matches!(name, "array_push" | "ngx_array_push"),
                        initialized: matches!(
                            name,
                            "calloc" | "kzalloc" | "pcalloc" | "ngx_pcalloc"
                        ),
                        fields: types.fields(view, key, target.start_byte()),
                        written: BTreeSet::new(),
                        last: None,
                    },
                );
            }
            "regex_exec" | "ngx_regex_exec" => {
                self.results.insert(key, ResultUse::default());
            }
            _ => (),
        }
        Ok(())
    }

    fn access(
        &mut self,
        view: &View<'a>,
        node: Node<'a>,
        types: &Types<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        if self.allocations.is_empty()
            || !matches!(
                (node.kind(), operator(view, node)),
                ("pointer_expression", "*")
                    | ("field_expression", "->")
                    | ("subscript_expression", _)
            )
        {
            return Ok(());
        }
        let Some(base) = node.child_by_field_name("argument") else {
            return Ok(());
        };
        if let Some(key) = object(view, base)?
            && let Some(alloc) = self.allocations.get_mut(key)
            && alloc.declaration == types.get(key, node.start_byte()).map(|d| d.name.id())
            && alloc.first_access
            && node.start_byte() >= alloc.origin.end_byte()
            && !self.guards.checked(view, key, alloc.origin, node)?
            && let Some(site) = Site::pair(view, Signal::Allocation, alloc.origin, node)
        {
            alloc.first_access = false;
            sites.push(site);
        }
        Ok(())
    }

    fn call(
        &mut self,
        view: &View<'a>,
        call: Node<'a>,
        types: &Types<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        let Some(name) = call_name(view, call)? else {
            if let Some((key, operation)) = method(view, call)? {
                if matches!(
                    operation,
                    "clear"
                        | "resize"
                        | "assign"
                        | "pop"
                        | "pop_back"
                        | "pop_front"
                        | "erase"
                        | "swap"
                ) {
                    self.guards.write(view, key, call)?;
                }
                self.atomic(view, call, operation, key, sites);
            }
            return Ok(());
        };
        let args = arguments(view, call)?;
        let Some(&first) = args.first() else {
            return Ok(());
        };
        let key = object(view, first)?;
        if matches!(name, "free" | "kfree" | "ngx_free") {
            if let Some(key) = key {
                // A discarded allocation need not have been fully initialized.
                if let Some(alloc) = self.allocations.remove(key)
                    && alloc.consumed
                {
                    alloc.finish(view, sites);
                }
                self.buffers.remove(key);
            }
            return Ok(());
        }
        if !self.allocations.is_empty() && !matches!(name, "memset" | "bzero") {
            for &arg in &args {
                if let Some(alloc) = self.allocations.get_mut(view.text(arg)) {
                    alloc.consumed = true;
                }
            }
        }
        match name {
            "memcpy" | "memmove" | "strncpy" | "fread" | "mempcpy" | "memcpy_s" => {
                if let Some(buffer) = key {
                    self.buffers.insert(buffer, call);
                }
            }
            "read" | "recv" | "recvfrom" | "pread" => {
                if let Some(&arg) = args.get(1)
                    && let Some(buffer) = object(view, arg)?
                {
                    self.buffers.insert(buffer, call);
                }
            }
            "memset" | "bzero" => {
                if (name == "bzero" || args.get(1).is_some_and(|n| nul(view.text(*n))))
                    && args.last().is_some_and(|n| !nul(view.text(*n)))
                {
                    if let Some(buffer) = buffer_base(view, first)? {
                        self.buffers.remove(buffer);
                    }
                    if let Some(alloc) = key.and_then(|k| self.allocations.get_mut(k)) {
                        alloc.initialized = true
                    }
                }
            }
            "strcpy" | "strncpy_s" | "sprintf" | "snprintf" | "fgets" => {
                if let Some(key) = key {
                    self.buffers.remove(key);
                }
            }
            "add_timer" | "ngx_add_timer" | "register_timer" => {
                if let Some(event) = key.and_then(|key| self.timers.get(key))
                    && !event.data
                    && let Some(handler) = event.handler
                {
                    sites.extend(Site::pair(view, Signal::Timer, handler, call));
                }
            }
            "strcmp" | "strncmp" | "memcmp" | "ngx_strcmp" | "ngx_strncmp" => {
                if let [a, b, ..] = args.as_slice() {
                    let (left, right) = (operand(view, *a)?, operand(view, *b)?);
                    for (field, text) in [(left, right), (right, left)] {
                        if view.changed(call.byte_range())
                            && matches!(
                                text.kind(),
                                "string_literal" | "concatenated_string" | "raw_string_literal"
                            )
                            && let Some(name) = protocol_field(view, field)?
                        {
                            let mut site = Site::new(Signal::Protocol, call);
                            site.name = Some(name.byte_range());
                            sites.push(site);
                        }
                    }
                }
            }
            _ if name.starts_with("atomic_") || name.starts_with("ngx_atomic_") => {
                if let Some(key) = key {
                    self.atomic(view, call, name, key, sites);
                }
                if matches!(name, "atomic_add" | "atomic_sub")
                    && let Some(&arg) = args.get(1)
                    && let Some(key) = object(view, arg)?
                {
                    self.atomic(view, call, name, key, sites);
                }
            }
            _ => (),
        }
        let mut consumers = native_format::inspect(view, call, name, &args, types, sites)?;
        if self.buffers.is_empty() {
            return Ok(());
        }
        match name {
            "strlen" | "use_as_str" | "puts" | "fputs" | "strdup" | "strchr" => {
                consumers.push(first)
            }
            "strcmp" | "strstr" | "strcat" => consumers.extend(args.iter().take(2)),
            "strcpy" => consumers.extend(args.get(1)),
            _ => (),
        }
        for arg in consumers {
            if let Some(buffer) = object(view, arg)?
                && let Some(&write) = self.buffers.get(buffer)
            {
                sites.extend(Site::pair(view, Signal::Buffer, write, call));
            }
        }
        Ok(())
    }

    fn atomic(
        &mut self,
        view: &View<'a>,
        call: Node<'a>,
        operation: &str,
        key: &'a str,
        sites: &mut Vec<Site>,
    ) {
        let op = operation.strip_prefix("atomic_").unwrap_or(operation);
        let op = op.strip_suffix("_explicit").unwrap_or(op);
        match op {
            "read" | "load" => {
                self.atomic_reads.insert(key, call);
            }
            "cmpxchg"
            | "compare_exchange_weak"
            | "compare_exchange_strong"
            | "ngx_atomic_cmp_set"
            | "cas" => {
                self.atomic_reads.remove(key);
            }
            "store" | "set" | "add" | "sub" | "inc" | "dec" | "fetch_add" | "fetch_sub"
            | "exchange" => {
                if let Some(read) = self.atomic_reads.remove(key) {
                    sites.extend(Site::pair(view, Signal::Atomic, read, call));
                }
            }
            _ => (),
        }
    }

    fn compare_result(
        &mut self,
        view: &View<'a>,
        node: Node<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        let op = operator(view, node);
        if !matches!(op, "<" | ">" | "==" | "!=" | "<=" | ">=") {
            return Ok(());
        }
        let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return Ok(());
        };
        let (left, right) = (operand(view, left)?, operand(view, right)?);
        let (value, negative) = if view.text(right) == "0" {
            (left, op == "<")
        } else if view.text(left) == "0" {
            (right, op == ">")
        } else {
            return Ok(());
        };
        if matches!(
            call_name(view, value)?,
            Some("regex_exec" | "ngx_regex_exec")
        ) {
            if negative && view.changed(node.byte_range()) {
                sites.push(Site::new(Signal::Tristate, node));
            }
        } else if let Some(usage) = self.results.get_mut(view.text(value)) {
            if negative {
                usage.negative = Some(node)
            } else {
                usage.other = true
            }
        }
        Ok(())
    }

    fn byte_order(&mut self, view: &View<'a>, node: Node<'a>, sites: &mut Vec<Site>) -> Result<()> {
        let mut part = node;
        let Some(parent) = (loop {
            view.charge()?;
            match part.parent() {
                Some(parent)
                    if matches!(
                        parent.kind(),
                        "parenthesized_expression" | "cast_expression"
                    ) =>
                {
                    part = parent
                }
                other => break other,
            }
        }) else {
            return Ok(());
        };
        if (parent.kind() == "assignment_expression"
            && parent.child_by_field_name("left") == Some(part))
            || matches!(
                parent.kind(),
                "field_expression" | "sizeof_expression" | "update_expression"
            )
        {
            return Ok(());
        }
        let key = view.text(node);
        let conversion = if parent.kind() == "argument_list"
            && let Some(call) = parent.parent()
        {
            matches!(
                call_name(view, call)?,
                Some(
                    "FROM_BE"
                        | "FROM_BE16"
                        | "FROM_BE32"
                        | "FROM_BE64"
                        | "ntohs"
                        | "ntohl"
                        | "ntohll"
                        | "be16toh"
                        | "be32toh"
                        | "be64toh"
                        | "be16_to_cpu"
                        | "be32_to_cpu"
                        | "be64_to_cpu"
                )
            )
        } else {
            false
        };
        let (same, opposite) = if conversion {
            (&mut self.converted, &self.raw)
        } else {
            (&mut self.raw, &self.converted)
        };
        if let Some(&other) = opposite.get(key) {
            sites.extend(Site::pair(view, Signal::ByteOrder, other, node));
        }
        same.insert(key, node);
        Ok(())
    }

    fn finish(self, view: &View<'a>, sites: &mut Vec<Site>) -> Result<()> {
        for alloc in self.allocations.into_values() {
            view.charge()?;
            alloc.finish(view, sites);
        }
        for usage in self.results.into_values() {
            view.charge()?;
            usage.finish(view, sites);
        }
        Ok(())
    }
}

/// Restrict string extraction to visible field accesses. A conventional
/// argv[index] option is a command argument even when its field is "value".
fn protocol_field<'a>(view: &View<'a>, mut field: Node<'a>) -> Result<Option<Node<'a>>> {
    if field.kind() == "call_expression"
        && let Some(function) = field.child_by_field_name("function")
        && function.kind() == "field_expression"
        && function
            .child_by_field_name("field")
            .is_some_and(|name| matches!(view.text(name), "c_str" | "data"))
        && arguments(view, field)?.is_empty()
        && let Some(receiver) = function.child_by_field_name("argument")
    {
        field = operand(view, receiver)?;
    }
    if field.kind() != "field_expression" {
        return Ok(None);
    }
    let Some(owner) = field.child_by_field_name("argument") else {
        return Ok(None);
    };
    let owner = operand(view, owner)?;
    if owner.kind() == "subscript_expression"
        && owner
            .child_by_field_name("argument")
            .is_some_and(|a| view.text(a) == "argv")
    {
        return Ok(None);
    }
    Ok(field.child_by_field_name("field"))
}

fn nul(text: &str) -> bool {
    matches!(
        text,
        "0" | "0u" | "0U" | "0x00" | r"'\0'" | r"'\x0'" | r"'\x00'" | r"'\00'" | r"'\000'"
    )
}

/// A terminator may be written as b[n], *(b + n) or through &b[n].
/// Resolve only direct offsets, never a separate pointer alias.
fn buffer_base<'a>(view: &View<'a>, base: Node<'a>) -> Result<Option<&'a str>> {
    let mut node = operand(view, base)?;
    if node.kind() == "pointer_expression"
        && operator(view, node) == "&"
        && let Some(arg) = node.child_by_field_name("argument")
    {
        node = operand(view, arg)?;
    }
    let origin = match node.kind() {
        "binary_expression" if operator(view, node) == "+" => node.child_by_field_name("left"),
        "subscript_expression" => node.child_by_field_name("argument"),
        _ => None,
    };
    object(view, origin.unwrap_or(node))
}

/// A literal exactly filling an explicitly sized char array leaves no
/// terminator. Avoid guessing the decoded size of escaped literals.
fn unterminated_array<'a>(view: &View<'a>, node: Node<'a>, value: Node<'a>) -> Result<bool> {
    let Some(array) = node
        .child_by_field_name("declarator")
        .filter(|n| n.kind() == "array_declarator")
    else {
        return Ok(false);
    };
    let Some(ty) = node.parent().and_then(|n| n.child_by_field_name("type")) else {
        return Ok(false);
    };
    if view.text(ty) != "char" {
        return Ok(false);
    }
    let capacity = array
        .child_by_field_name("size")
        .and_then(|n| view.text(n).parse::<usize>().ok());
    match value.kind() {
        "string_literal" => {
            let literal = view.text(value);
            Ok(!literal.contains('\\')
                && literal.is_ascii()
                && capacity == Some(literal.len().saturating_sub(2)))
        }
        "initializer_list" => {
            let values = view.children(value)?;
            Ok(!values.is_empty()
                && capacity.is_none_or(|size| size == values.len())
                && values.iter().all(|n| {
                    matches!(n.kind(), "char_literal" | "number_literal") && !nul(view.text(*n))
                }))
        }
        _ => Ok(false),
    }
}
