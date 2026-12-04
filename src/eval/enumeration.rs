use std::collections::HashSet;
use std::rc::Rc;

use crate::diag::Span;
use crate::model::cursor::{Operand, Seen, Stream};
use crate::model::{
    ChirpInt, CodePoint, ComposedSet, EnumValue, EnumerationCursor, FiniteValue, NativeId, Nature,
    SameKey, StructValue, Trait, Value,
};

use super::{call, sets, Completion, Evaluator, Signal};
use crate::ir::query;

fn implementation(
    eval: &mut Evaluator,
    protocol: Option<Rc<Trait>>,
    receiver: &Value,
) -> Option<Rc<StructValue>> {
    let protocol = protocol?;
    let nature = receiver.nature();
    if sets::check_trait_belongs(eval, &protocol, &nature) {
        eval.registry.get_implementation(&protocol, &nature)
    } else {
        None
    }
}

fn operation(
    eval: &mut Evaluator,
    implementation: &StructValue,
    method: &str,
    receiver: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let callable = implementation.members.get(method).ok_or_else(|| {
        eval.trap_error(
            format!("protocol implementation is missing `{method}`"),
            span,
        )
    })?;
    eval.pure_eval_depth += 1;
    let completion = call::invoke_admitted_receiver(eval, callable, receiver, span);
    eval.pure_eval_depth -= 1;
    match completion? {
        Completion::Value(value) => Ok(value),
        Completion::NoValue => Err(eval.trap_error(
            format!("obligation violation: protocol operation `{method}` yielded no value"),
            span,
        )),
    }
}

fn guard(
    eval: &mut Evaluator,
    implementation: &StructValue,
    name: &str,
    receiver: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    let value = operation(eval, implementation, name, receiver, span)?;
    if let Value::Bool(answer) = value {
        Ok(answer)
    } else {
        Err(eval.trap_error(
            format!("obligation violation: protocol decision `{name}` must yield a Boolean"),
            span,
        ))
    }
}

fn enumerable_impl(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<Option<Rc<StructValue>>, Signal> {
    let Some(imp) = implementation(eval, eval.registry.enumerable_trait.clone(), source) else {
        return Ok(None);
    };
    Ok(guard(eval, &imp, "can_enumerate", source, span)?.then_some(imp))
}

pub(super) fn is_enumerable(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if eval.registry.enumerable_trait.is_none() {
        return builtin_can_enumerate(eval, source, span);
    }
    Ok(enumerable_impl(eval, source, span)?.is_some())
}

pub(super) fn is_finite(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if eval.registry.enumerable_trait.is_none() {
        return Ok(
            builtin_can_enumerate(eval, source, span)? && builtin_finite(eval, source, span)?
        );
    }
    let Some(imp) = enumerable_impl(eval, source, span)? else {
        return Ok(false);
    };
    guard(eval, &imp, "is_finite", source, span)
}

pub(crate) fn tracks_set_duplicates(source: &Value) -> bool {
    match source {
        Value::EnumeratedSet(_)
        | Value::Nature(_)
        | Value::RangeSet(_)
        | Value::TupleShape(_)
        | Value::SeqOfSet(_) => false,
        Value::ComposedSet(set) if matches!(set.as_ref(), ComposedSet::Union(..)) => false,
        _ => true,
    }
}

pub(crate) fn check_set_item(
    eval: &mut Evaluator,
    source: &Value,
    item: &Value,
    seen: Option<&mut HashSet<SameKey>>,
    span: Option<Span>,
) -> Result<super::env::BelongingFact, Signal> {
    let observations = eval.stability.absence_observations;
    if !sets::belongs(eval, item, source, span)? {
        return Err(eval.trap_error(
            "obligation violation: enumeration yielded a value that does not belong to the source set",
            span,
        ));
    }
    if seen.is_some_and(|seen| !seen.insert(SameKey(item.clone()))) {
        return Err(eval.trap_error(
            "obligation violation: set enumeration yielded the same value twice",
            span,
        ));
    }
    Ok(super::env::BelongingFact {
        candidate: item.clone(),
        set: source.clone(),
        revision: eval.registry.revision(),
        stable: observations == eval.stability.absence_observations,
    })
}

pub(crate) fn start(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if eval.registry.enumerable_trait.is_none() && builtin_can_enumerate(eval, source, span)? {
        return builtin_start(eval, source, span);
    }
    let imp = enumerable_impl(eval, source, span)?.ok_or_else(|| {
        eval.trap_error(
            format!("value of nature {} is not enumerable", source.nature()),
            span,
        )
    })?;
    let cursor = operation(eval, &imp, "start", source, span)?;
    if implementation(eval, eval.registry.cursor_trait.clone(), &cursor).is_none()
        || implementation(eval, eval.registry.dereferenceable_trait.clone(), &cursor).is_none()
    {
        return Err(eval.trap_error(
            "obligation violation: `_Enumerable.start` must yield a `_Cursor` and `_Dereferenceable` value",
            span,
        ));
    }
    Ok(cursor)
}

pub(crate) fn live(
    eval: &mut Evaluator,
    cursor: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    if let Value::EnumerationCursor(cursor) = cursor {
        return Ok(cursor.current.is_some());
    }
    let imp = implementation(eval, eval.registry.dereferenceable_trait.clone(), cursor)
        .ok_or_else(|| {
            eval.trap_error(
                format!(
                    "value of nature {} does not implement `_Dereferenceable`",
                    cursor.nature()
                ),
                span,
            )
        })?;
    guard(eval, &imp, "can_deref", cursor, span)
}

pub(crate) fn read(
    eval: &mut Evaluator,
    cursor: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if let Value::EnumerationCursor(cursor) = cursor {
        return builtin_read(eval, cursor, span);
    }
    let imp = implementation(eval, eval.registry.dereferenceable_trait.clone(), cursor)
        .ok_or_else(|| {
            eval.trap_error("cursor lost its `_Dereferenceable` implementation", span)
        })?;
    operation(eval, &imp, "deref", cursor, span)
}

pub(crate) fn advance(
    eval: &mut Evaluator,
    cursor: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if let Value::EnumerationCursor(cursor) = cursor {
        return builtin_advance(eval, cursor, span);
    }
    let imp = implementation(eval, eval.registry.cursor_trait.clone(), cursor)
        .ok_or_else(|| eval.trap_error("cursor does not implement `_Cursor`", span))?;
    let following = operation(eval, &imp, "next", cursor, span)?;
    if !crate::model::same_nature(&cursor.nature(), &following.nature()) {
        return Err(eval.trap_error(
            "obligation violation: `_Cursor.next` must yield a cursor of the same nature",
            span,
        ));
    }
    Ok(following)
}

pub(super) fn invoke_builtin(
    eval: &mut Evaluator,
    id: NativeId,
    receiver: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    match id {
        NativeId::EnumerationCan => builtin_can_enumerate(eval, receiver, span).map(Value::Bool),
        NativeId::EnumerationFinite => builtin_finite(eval, receiver, span).map(Value::Bool),
        NativeId::EnumerationStart => builtin_start(eval, receiver, span),
        NativeId::CursorCanAdvance => {
            if implementation(eval, eval.registry.dereferenceable_trait.clone(), receiver).is_none()
            {
                return Ok(Value::Bool(false));
            }
            live(eval, receiver, span).map(Value::Bool)
        }

        NativeId::BuiltinCursorCanDeref => live(eval, receiver, span).map(Value::Bool),
        NativeId::BuiltinCursorDeref => read(eval, receiver, span),
        NativeId::BuiltinCursorNext => advance(eval, receiver, span),
        _ => unreachable!("non-enumeration intrinsic"),
    }
}

fn builtin_can_enumerate(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    Ok(match source {
        Value::Seq(_)
        | Value::String(_)
        | Value::EnumeratedSet(_)
        | Value::Nature(
            Nature::Bool | Nature::Int | Nature::Char | Nature::Enum(_) | Nature::Finite(_),
        ) => true,
        Value::RangeSet(range) => matches!(range.bound_nature(), Nature::Int | Nature::Char),
        Value::TupleShape(shape) => shape.0.is_empty(),
        Value::SeqOfSet(set) => set.0.is_empty_enumerated_set(),
        Value::PredicateSet(set) => is_enumerable(eval, set.domain(), span)?,
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Intersection(left, right) => {
                is_finite(eval, left, span)? || is_finite(eval, right, span)?
            }
            ComposedSet::Union(left, right) => {
                is_enumerable(eval, left, span)? && is_enumerable(eval, right, span)?
            }
            ComposedSet::Complement(_) => false,
        },
        _ => false,
    })
}

fn builtin_finite(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<bool, Signal> {
    Ok(match source {
        Value::Seq(_)
        | Value::String(_)
        | Value::EnumeratedSet(_)
        | Value::Nature(Nature::Bool | Nature::Char | Nature::Enum(_) | Nature::Finite(_)) => true,
        Value::RangeSet(range) => match range.bound_nature() {
            Nature::Char => true,
            Nature::Int => range.is_two_bounded(),
            _ => false,
        },
        Value::TupleShape(shape) => shape.0.is_empty(),
        Value::SeqOfSet(set) => set.0.is_empty_enumerated_set(),
        Value::PredicateSet(set) => {
            is_finite(eval, set.domain(), span)?
                && query::normal_belonging_over(eval, source, set.domain())
        }
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Union(left, right) => {
                is_finite(eval, left, span)? && is_finite(eval, right, span)?
            }
            ComposedSet::Intersection(left, right) => {
                if is_finite(eval, left, span)? {
                    query::normal_belonging_over(eval, right, left)
                } else {
                    is_finite(eval, right, span)?
                        && query::normal_belonging_over(eval, left, right)
                }
            }

            ComposedSet::Complement(_) => false,
        },
        _ => false,
    })
}

fn builtin_start(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let stream = builtin_stream(eval, source, span)?;
    cursor_at_next(eval, stream, span)
}

fn cursor_at_next(
    eval: &mut Evaluator,
    mut remaining: Stream,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let current = pull_stream(eval, &mut remaining, span)?.map(SameKey);
    if current.is_none() {
        remaining = Stream::End;
    }
    Ok(Value::EnumerationCursor(Rc::new(EnumerationCursor {
        current,
        remaining,
    })))
}

fn builtin_read(
    eval: &Evaluator,
    cursor: &EnumerationCursor,
    span: Option<Span>,
) -> Result<Value, Signal> {
    cursor
        .current
        .as_ref()
        .map(|value| value.0.clone())
        .ok_or_else(|| eval.trap_error("cannot dereference an end cursor", span))
}

fn builtin_advance(
    eval: &mut Evaluator,
    cursor: &EnumerationCursor,
    span: Option<Span>,
) -> Result<Value, Signal> {
    if cursor.current.is_none() {
        return Err(eval.trap_error("cannot advance an end cursor", span));
    }
    cursor_at_next(eval, cursor.remaining.clone(), span)
}

fn operand(source: &Value) -> Operand {
    Operand::Source(SameKey(source.clone()))
}

fn pull_operand(
    eval: &mut Evaluator,
    operand: &mut Operand,
    span: Option<Span>,
) -> Result<Option<Value>, Signal> {
    let cursor = match operand {
        Operand::Source(source) => start(eval, &source.0, span)?,
        Operand::Advance(cursor) => advance(eval, &cursor.0, span)?,
        Operand::End => return Ok(None),
    };
    if !live(eval, &cursor, span)? {
        *operand = Operand::End;
        return Ok(None);
    }
    let item = read(eval, &cursor, span)?;
    *operand = Operand::Advance(SameKey(cursor));
    Ok(Some(item))
}

fn pull_stream(
    eval: &mut Evaluator,
    stream: &mut Stream,
    span: Option<Span>,
) -> Result<Option<Value>, Signal> {
    Ok(match stream {
        Stream::End => None,
        Stream::Items { items, index } => {
            let Value::Seq(items) = &items.0 else {
                unreachable!("item stream holds a sequence")
            };
            let next = items.get(*index).cloned();
            *index += usize::from(next.is_some());
            next
        }

        Stream::String { string, index } => {
            let next = string.get(*index).map(Value::Char);
            *index += usize::from(next.is_some());
            next
        }

        Stream::Integers {
            current,
            upper,
            descending,
        } => {
            if upper.as_ref().is_some_and(|upper| *current > *upper) {
                return Ok(None);
            }
            let value = Value::Int(current.clone());
            *current = current.add(&ChirpInt::from_i64(if *descending { -1 } else { 1 }));
            Some(value)
        }

        Stream::AllIntegers(current) => {
            let value = Value::Int(current.clone());
            *current = if *current <= ChirpInt::from_i64(0) {
                current.neg().add(&ChirpInt::from_i64(1))
            } else {
                current.neg()
            };
            Some(value)
        }

        Stream::Characters { current, upper } => {
            if *current > *upper {
                return Ok(None);
            }
            let value = Value::Char(CodePoint(*current));
            *current += 1;
            Some(value)
        }

        Stream::Filter { input, test } => {
            while let Some(item) = pull_operand(eval, input, span)? {
                if sets::belongs(eval, &item, &test.0, span)? {
                    return Ok(Some(item));
                }
            }
            None
        }

        Stream::Union {
            operands,
            turn,
            seen,
        } => {
            while operands
                .iter()
                .any(|source| !matches!(source, Operand::End))
            {
                let side = *turn;
                *turn = 1 - side;
                if let Some(item) = pull_operand(eval, &mut operands[side], span)? {
                    let value = SameKey(item.clone());
                    if !Seen::contains(seen.as_deref(), &value) {
                        *seen = Some(Rc::new(Seen {
                            value,
                            previous: seen.take(),
                        }));
                        return Ok(Some(item));
                    }
                }
            }
            None
        }
    })
}

fn items(values: Vec<Value>) -> Stream {
    Stream::Items {
        items: SameKey(Value::Seq(Rc::from(values))),
        index: 0,
    }
}

fn builtin_stream(
    eval: &mut Evaluator,
    source: &Value,
    span: Option<Span>,
) -> Result<Stream, Signal> {
    Ok(match source {
        Value::Seq(_) => Stream::Items {
            items: SameKey(source.clone()),
            index: 0,
        },
        Value::String(string) => Stream::String {
            string: string.clone(),
            index: 0,
        },
        Value::EnumeratedSet(set) => {
            let mut seen = HashSet::with_capacity(set.0.len());
            let mut values: Vec<_> = set
                .0
                .iter()
                .filter(|value| seen.insert(SameKey((*value).clone())))
                .cloned()
                .collect();
            sets::sort_if_uniform_orderable(eval, &mut values, span)?;
            items(values)
        }

        Value::Nature(Nature::Bool) => items(vec![Value::Bool(false), Value::Bool(true)]),
        Value::Nature(Nature::Enum(def)) => items(
            def.symbols
                .iter()
                .map(|symbol| {
                    Value::EnumValue(Rc::new(EnumValue {
                        def: def.clone(),
                        symbol: symbol.clone(),
                    }))
                })
                .collect(),
        ),
        Value::Nature(Nature::Finite(nature)) => items(
            (0..nature.count)
                .map(|index| {
                    Value::FiniteValue(Rc::new(FiniteValue {
                        nature: nature.clone(),
                        index,
                    }))
                })
                .collect(),
        ),
        Value::Nature(Nature::Int) => Stream::AllIntegers(ChirpInt::from_i64(0)),
        Value::Nature(Nature::Char) => Stream::Characters {
            current: 0,
            upper: CodePoint::MAX,
        },
        Value::RangeSet(range) if matches!(range.bound_nature(), Nature::Char) => {
            match sets::char_interval(range) {
                Some((current, upper)) => Stream::Characters { current, upper },
                None => Stream::End,
            }
        }

        Value::RangeSet(range) if matches!(range.bound_nature(), Nature::Int) => {
            let bound = |bound: &crate::model::RangeBound, delta| {
                let Value::Int(value) = &bound.value else {
                    unreachable!()
                };
                if bound.inclusive {
                    value.clone()
                } else {
                    value.add(&ChirpInt::from_i64(delta))
                }
            };
            if let Some(lower) = &range.lower {
                Stream::Integers {
                    current: bound(lower, 1),
                    upper: range.upper.as_ref().map(|upper| bound(upper, -1)),
                    descending: false,
                }
            } else {
                Stream::Integers {
                    current: bound(range.upper.as_ref().expect("range has an endpoint"), -1),
                    upper: None,
                    descending: true,
                }
            }
        }

        Value::TupleShape(shape) if shape.0.is_empty() => items(vec![Value::Seq(Rc::from([]))]),
        Value::SeqOfSet(set) if set.0.is_empty_enumerated_set() => {
            items(vec![Value::Seq(Rc::from([]))])
        }
        Value::PredicateSet(set) => Stream::Filter {
            input: operand(set.domain()),
            test: SameKey(source.clone()),
        },
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Union(left, right) => Stream::Union {
                operands: [operand(left), operand(right)],
                turn: 0,
                seen: None,
            },
            ComposedSet::Intersection(left, right) if is_finite(eval, left, span)? => {
                Stream::Filter {
                    input: operand(left),
                    test: SameKey(right.clone()),
                }
            }

            ComposedSet::Intersection(left, right) if is_finite(eval, right, span)? => {
                Stream::Filter {
                    input: operand(right),
                    test: SameKey(left.clone()),
                }
            }

            _ => return Err(eval.trap_error("set is not enumerable", span)),
        },
        _ => {
            return Err(eval.trap_error(
                format!("value of nature {} is not enumerable", source.nature()),
                span,
            ))
        }
    })
}
