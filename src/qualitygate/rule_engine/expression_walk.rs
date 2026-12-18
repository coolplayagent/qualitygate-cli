//! One lexical walk for V3 and V4. Schemas supply typed leaves and source locations.
//! No intermediate tree, clock, or snapshot state is owned by the walker.

use super::scalar_collections::{Atom, Item, Membership, Outcome, Text, Value, Work};
use crate::domain::operator::Relation;
use crate::rule_catalog::expression_node::{
    Expression, Literal, Logic, Node, Predicate, Replacement, SetOperation,
};
use anyhow::{Context, Result, bail};
use regex::Regex;
use std::{collections::BTreeMap, fmt, ops::Range, sync::Arc};

/// Versions provide the record projection. The expression's own schema
/// controls child roles, scalar conversion and the evidence root.
pub trait Language<'a>: Sized {
    type Expr: Expression<Number = Self::Number, Field = Self::Field, Scalar = Self::Scalar> + 'a;
    type Number: Clone + Ord + 'a;
    type Field: Copy;
    type Scalar: 'a;
    type Fact: 'a;
    type Location;

    fn field(fact: &Self::Fact, name: Self::Field) -> Result<Atom<'a, Self::Number>>;
    fn location(fact: &Self::Fact) -> Self::Location;
}

pub fn atom<N: Clone>(value: Literal<'_, N>) -> Atom<'_, N> {
    match value {
        Literal::Bool(value) => Atom::Bool(value),
        Literal::Number(value) => Atom::Number(value.into_owned()),
        Literal::Text(value) => Atom::Text(Text::Input(value)),
    }
}

// Keep only the parent and this operand on the stack. Rendering a pointer
// is necessary only when a diagnostic actually retains it.
enum Pointer<'p> {
    Root(&'static str),
    Field(&'p Pointer<'p>, &'static str),
    Argument(&'p Pointer<'p>, usize),
}

impl fmt::Display for Pointer<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root(name) => write!(f, "/{name}"),
            Self::Field(parent, key) => write!(f, "{parent}/{key}"),
            Self::Argument(parent, index) => write!(f, "{parent}/args/{index}"),
        }
    }
}

/// A direct field read on a captured source has no free variables. Filters and
/// computed bodies may depend on the caller or produce per-row observations.
fn independent_column<E: Expression>(projection: &E) -> bool {
    let Node::Map {
        input,
        binding,
        body,
    } = projection.node()
    else {
        return false;
    };
    if !matches!(input.node(), Node::Source(_) | Node::Entities) {
        return false;
    }
    match body.node() {
        Node::Field(_, None) => true,
        Node::Field(_, Some(of)) => matches!(of.node(), Node::Variable(name) if name == binding),
        _ => false,
    }
}

/// The projection is local to this invocation of one loop. The lookup value,
/// its binding and the boolean observation still belong to the individual row.
enum LoopBody<'a, E: Expression> {
    Expression(&'a E),
    Contains {
        column: Membership<Vec<Item<'a, E::Number>>>,
        value: &'a E,
    },
}

struct Engine<'a, L: Language<'a>> {
    facts: Vec<L::Fact>,
    sources: BTreeMap<&'a str, Range<usize>>,
    patterns: &'a BTreeMap<String, Regex>,
    variables: Vec<(&'a str, Item<'a, L::Number>)>,
    work: Work<'a, L::Location>,
}

pub fn evaluate<'a, L: Language<'a>>(
    expression: &'a L::Expr,
    facts: Vec<L::Fact>,
    sources: BTreeMap<&'a str, Range<usize>>,
    patterns: &'a BTreeMap<String, Regex>,
    expired: &'a dyn Fn() -> bool,
) -> Result<Outcome<L::Location>> {
    let mut engine = Engine::<L> {
        facts,
        sources,
        patterns,
        variables: Vec::new(),
        work: Work::new(expired),
    };
    let passed = engine
        .eval(expression, None, &Pointer::Root(L::Expr::ROOT))?
        .boolean()?;
    engine.work.finish(passed, engine.sources)
}

impl<'a, L: Language<'a>> Engine<'a, L> {
    fn eval(
        &mut self,
        expression: &'a L::Expr,
        current: Option<&Item<'a, L::Number>>,
        pointer: &Pointer<'_>,
    ) -> Result<Value<'a, L::Number>> {
        self.visit(current, pointer, |frame| frame.apply(expression))
    }

    fn visit(
        &mut self,
        current: Option<&Item<'a, L::Number>>,
        pointer: &Pointer<'_>,
        apply: impl FnOnce(&mut Frame<'_, 'a, L>) -> Result<Value<'a, L::Number>>,
    ) -> Result<Value<'a, L::Number>> {
        self.work.step(1)?;
        let value = apply(&mut Frame {
            engine: self,
            current,
            pointer,
        })?;
        self.work
            .observe(&value, pointer, current, &self.variables, |i| {
                L::location(&self.facts[i])
            });
        Ok(value)
    }

    // Keep a binding visible through observation, then restore the outer scope
    // on both success and error. Validation has already bounded lexical depth.
    fn bound(
        &mut self,
        body: &mut LoopBody<'a, L::Expr>,
        binding: Option<&'a str>,
        item: &Item<'a, L::Number>,
        pointer: &Pointer<'_>,
    ) -> Result<Value<'a, L::Number>> {
        if let Some(name) = binding {
            self.variables.push((name, item.clone()));
        }
        let outcome = self.visit(Some(item), pointer, |frame| match body {
            LoopBody::Expression(expr) => frame.apply(expr),
            LoopBody::Contains { column, value } => {
                let needle = frame.child(value, "value")?.item()?;
                let found = frame.engine.work.lookup(column, &needle)?;
                Ok(frame.boolean(found))
            }
        });
        if binding.is_some() {
            self.variables.pop();
        }
        outcome
    }
}

struct Frame<'s, 'a, L: Language<'a>> {
    engine: &'s mut Engine<'a, L>,
    current: Option<&'s Item<'a, L::Number>>,
    pointer: &'s Pointer<'s>,
}

impl<'a, L: Language<'a>> Frame<'_, 'a, L> {
    fn apply(&mut self, expr: &'a L::Expr) -> Result<Value<'a, L::Number>> {
        match expr.node() {
            Node::Literal(value) => self.literal(atom(value)),
            Node::Entities => self.source("entities"),
            Node::Source(name) => self.source(name),
            Node::Variable(name) => self.variable(name),
            Node::Field(field, of) => self.field(field, of),
            Node::Logic(op, args) => self.logic(op, args),
            Node::Not(arg) => self.negate(arg),
            Node::Predicate {
                op,
                input,
                binding,
                predicate,
            } => self.predicate(op, input, binding, predicate),
            Node::Map {
                input,
                binding,
                body,
            } => self.map(input, binding, body),
            Node::Count(input) => self.count(input),
            Node::Distinct(input) => self.distinct(input),
            Node::Contains { input, value } => self.contains(input, value),
            Node::Set(op, left, right) => self.set(op, left, right),
            Node::Compare(left, relation, right) => self.compare(left, relation, right),
            Node::In(value, set) => self.member(value, set),
            Node::Matches(value, pattern) => self.matches(value, pattern),
            Node::Concat(args) => self.concat(args),
            Node::Replace {
                mode,
                value,
                from,
                to,
            } => self.replace(mode, value, from, to),
        }
    }

    fn child(&mut self, expr: &'a L::Expr, key: &'static str) -> Result<Value<'a, L::Number>> {
        self.engine
            .eval(expr, self.current, &Pointer::Field(self.pointer, key))
    }

    fn arg(&mut self, expr: &'a L::Expr, index: usize) -> Result<Value<'a, L::Number>> {
        self.engine
            .eval(expr, self.current, &Pointer::Argument(self.pointer, index))
    }

    fn input(&mut self, expr: &'a L::Expr) -> Result<Vec<Item<'a, L::Number>>> {
        self.child(expr, "input")?.collection()
    }

    fn boolean(&self, passed: bool) -> Value<'a, L::Number> {
        Value::scalar(Atom::Bool(passed), self.current)
    }

    #[inline]
    fn scalar(
        &mut self,
        atom: Atom<'a, L::Number>,
        origin: Option<&Item<'a, L::Number>>,
    ) -> Result<Value<'a, L::Number>> {
        if let Atom::Text(text) = &atom {
            self.engine.work.allocate(text.as_str().len())?;
        }
        Ok(Value::scalar(atom, origin))
    }

    fn literal(&mut self, atom: Atom<'a, L::Number>) -> Result<Value<'a, L::Number>> {
        self.scalar(atom, self.current)
    }

    fn source(&mut self, name: &str) -> Result<Value<'a, L::Number>> {
        let indices = self
            .engine
            .sources
            .get(name)
            .with_context(|| format!("Unavailable source: {name}"))?;
        let len = indices.len();
        self.engine.work.step(len)?;
        self.engine
            .work
            .allocate(len.saturating_mul(std::mem::size_of::<Item<L::Number>>()))?;
        Ok(Value::Collection(
            indices
                .clone()
                .map(|i| Item {
                    atom: Atom::Entity(i),
                    origin: Some(i),
                })
                .collect(),
        ))
    }

    fn variable(&self, name: &str) -> Result<Value<'a, L::Number>> {
        let (_, item) = self
            .engine
            .variables
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .with_context(|| format!("Unbound variable: {name}"))?;
        Ok(Value::Item(item.clone()))
    }

    fn field(&mut self, name: L::Field, of: Option<&'a L::Expr>) -> Result<Value<'a, L::Number>> {
        let target;
        let item = match of {
            Some(of) => {
                target = self.child(of, "of")?.item()?;
                &target
            }
            None => self.current.context("Missing entity binding")?,
        };
        let Atom::Entity(index) = item.atom else {
            bail!("Field target must be an entity");
        };
        let atom = L::field(&self.engine.facts[index], name)?;
        self.scalar(atom, Some(item))
    }

    /// Boolean results never short-circuit. Remaining branches may exhaust a
    /// budget or expose missing facts even after the answer is determined.
    fn logic(&mut self, op: Logic, args: &'a [L::Expr]) -> Result<Value<'a, L::Number>> {
        let mut passed = matches!(op, Logic::And);
        for (index, arg) in args.iter().enumerate() {
            let value = self.arg(arg, index)?.boolean()?;
            match op {
                Logic::And => passed &= value,
                Logic::Or => passed |= value,
            }
        }
        Ok(self.boolean(passed))
    }

    fn negate(&mut self, arg: &'a L::Expr) -> Result<Value<'a, L::Number>> {
        let value = self.child(arg, "arg")?.boolean()?;
        Ok(self.boolean(!value))
    }

    fn loop_body(
        &mut self,
        expr: &'a L::Expr,
        pointer: &Pointer<'_>,
        iterations: usize,
    ) -> Result<LoopBody<'a, L::Expr>> {
        if iterations > 1
            && let Node::Contains { input, value } = expr.node()
            && independent_column(input)
        {
            // A direct field is text or a number. Its map cannot emit a
            // boolean observation, and every field is still read and charged.
            let items = self
                .engine
                .eval(input, None, &Pointer::Field(pointer, "input"))?
                .collection()?;
            let column = self.engine.work.projected_column(items, iterations)?;
            return Ok(LoopBody::Contains { column, value });
        }
        Ok(LoopBody::Expression(expr))
    }

    fn predicate(
        &mut self,
        op: Predicate,
        input: &'a L::Expr,
        binding: Option<&'a str>,
        predicate: &'a L::Expr,
    ) -> Result<Value<'a, L::Number>> {
        let mut result = matches!(op, Predicate::All);
        let mut output = Vec::new();
        let items = self.input(input)?;
        let pointer = Pointer::Field(self.pointer, "predicate");
        let mut predicate = self.loop_body(predicate, &pointer, items.len())?;
        for item in items {
            self.engine.work.step(1)?;
            let passed = self
                .engine
                .bound(&mut predicate, binding, &item, &pointer)?
                .boolean()?;
            match op {
                Predicate::All => result &= passed,
                Predicate::Any => result |= passed,
                Predicate::Filter if passed => self.engine.work.push(&mut output, item)?,
                Predicate::Filter => {}
            }
        }
        match op {
            Predicate::Filter => Ok(Value::Collection(output)),
            _ => Ok(self.boolean(result)),
        }
    }

    fn map(
        &mut self,
        input: &'a L::Expr,
        binding: &'a str,
        body: &'a L::Expr,
    ) -> Result<Value<'a, L::Number>> {
        let mut output = Vec::new();
        let items = self.input(input)?;
        let pointer = Pointer::Field(self.pointer, "body");
        let mut body = self.loop_body(body, &pointer, items.len())?;
        for item in items {
            self.engine.work.step(1)?;
            let value = self
                .engine
                .bound(&mut body, Some(binding), &item, &pointer)?;
            self.engine.work.push(&mut output, value.item()?)?;
        }
        Ok(Value::Collection(output))
    }

    fn count(&mut self, input: &'a L::Expr) -> Result<Value<'a, L::Number>> {
        let count = self.input(input)?.len();
        Ok(Value::scalar(
            Atom::Number(L::Expr::integer(count as i64)),
            self.current,
        ))
    }

    fn distinct(&mut self, input: &'a L::Expr) -> Result<Value<'a, L::Number>> {
        let items = self.input(input)?;
        Ok(Value::Collection(self.engine.work.distinct(items)?))
    }

    fn contains(&mut self, input: &'a L::Expr, value: &'a L::Expr) -> Result<Value<'a, L::Number>> {
        let items = self.input(input)?;
        let value = self.child(value, "value")?.item()?;
        let found = self.engine.work.contains(&items, &value)?;
        Ok(self.boolean(found))
    }

    fn set(
        &mut self,
        op: SetOperation,
        left: &'a L::Expr,
        right: &'a L::Expr,
    ) -> Result<Value<'a, L::Number>> {
        let left = self.child(left, "left")?.collection()?;
        let right = self.child(right, "right")?.collection()?;
        self.engine
            .work
            .set_operation(left, &right, op, self.current, self.pointer, |i| {
                L::location(&self.engine.facts[i])
            })
    }

    fn compare(
        &mut self,
        left: &'a L::Expr,
        relation: Relation,
        right: &'a L::Expr,
    ) -> Result<Value<'a, L::Number>> {
        let left = self.child(left, "left")?.item()?;
        let right = self.child(right, "right")?.item()?;
        let passed = self.engine.work.compare(&left, relation, &right)?;
        Ok(self.boolean(passed))
    }

    fn member(&mut self, value: &'a L::Expr, set: &'a [L::Scalar]) -> Result<Value<'a, L::Number>> {
        let value = self.child(value, "value")?.item()?;
        let mut found = false;
        for scalar in set {
            let item = self.literal(atom(L::Expr::literal(scalar)))?.item()?;
            found |= self.engine.work.compare(&value, Relation::Eq, &item)?;
        }
        Ok(self.boolean(found))
    }

    fn matches(&mut self, value: &'a L::Expr, pattern: &str) -> Result<Value<'a, L::Number>> {
        let text = self.child(value, "value")?.string()?;
        let text = text.as_str();
        self.engine.work.scan(text.len())?;
        let regex = self
            .engine
            .patterns
            .get(pattern)
            .context("Missing validated regex")?;
        Ok(self.boolean(regex.is_match(text)))
    }

    fn concat(&mut self, args: &'a [L::Expr]) -> Result<Value<'a, L::Number>> {
        let mut output = String::new();
        for (index, arg) in args.iter().enumerate() {
            let value = self.arg(arg, index)?.string()?;
            let text = value.as_str();
            self.engine.work.scan(text.len())?;
            self.engine.work.allocate(text.len())?;
            output.push_str(text);
        }
        self.engine.work.allocate(output.len())?;
        Ok(Value::scalar(
            Atom::Text(Text::Computed(Arc::from(output))),
            self.current,
        ))
    }

    fn replace(
        &mut self,
        mode: Replacement,
        value: &'a L::Expr,
        from: &str,
        to: &str,
    ) -> Result<Value<'a, L::Number>> {
        let value = self.child(value, "value")?.item()?;
        self.engine.work.replace(value, from, to, mode)
    }
}
