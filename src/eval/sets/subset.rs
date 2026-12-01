use super::*;

pub(in crate::eval) fn sort_if_uniform_orderable(
    eval: &mut Evaluator,
    items: &mut [Value],
    span: Option<Span>,
) -> Result<(), Signal> {
    if items.len() <= 1 {
        return Ok(());
    }
    if items.iter().all(|v| matches!(v, Value::Int(_))) {
        items.sort_by(|a, b| match (a, b) {
            (Value::Int(x), Value::Int(y)) => x.cmp(y),
            _ => Ordering::Equal,
        });
        return Ok(());
    }
    if items.iter().all(|v| matches!(v, Value::Char(_))) {
        items.sort_by(|a, b| match (a, b) {
            (Value::Char(x), Value::Char(y)) => x.cmp(y),
            _ => Ordering::Equal,
        });
        return Ok(());
    }
    let first_nat = items[0].nature();
    if items.iter().all(|v| same_nature(&v.nature(), &first_nat))
        && is_orderable_nature(eval, &first_nat)
    {
        for i in 1..items.len() {
            let mut j = i;
            while j > 0 {
                let ord = orderable_cmp(eval, &items[j - 1], &items[j], span)?;
                if ord == Ordering::Greater {
                    items.swap(j - 1, j);
                    j -= 1;
                } else {
                    break;
                }
            }
        }
    } else {
        items.sort_by_cached_key(crate::model::same::canonical_key);
    }
    Ok(())
}

#[inline(never)]
fn try_subset_tuple_shape(
    eval: &mut Evaluator,
    ta: &TupleShape,
    b: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    if ta.0.is_empty() {
        let empty = Value::Seq(Rc::from(Vec::new()));
        return Ok(Some(belongs(eval, &empty, b, span)?));
    }
    match b {
        Value::TupleShape(tb) if ta.0.len() == tb.0.len() => {
            for (ca, cb) in ta.0.iter().zip(tb.0.iter()) {
                if try_subset(eval, ca, cb, budget, span)? != Some(true) {
                    return Ok(None);
                }
            }
            Ok(Some(true))
        }

        Value::Nature(Nature::Seq) => Ok(Some(true)),
        Value::SeqOfSet(db) => {
            for ca in &ta.0 {
                if try_subset(eval, ca, &db.0, budget, span)? != Some(true) {
                    return Ok(None);
                }
            }
            Ok(Some(true))
        }

        _ => Ok(None),
    }
}

pub fn try_subset(
    eval: &mut Evaluator,
    a: &Value,
    b: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    // Mandatory floor (independent of `proof_budget`, runs even at budget == 0):
    if same(a, b) {
        return Ok(Some(true));
    }
    if a.is_empty_enumerated_set() || is_universal_value(eval, b) {
        return Ok(Some(true));
    }

    // Two enumerated sets
    if let (Value::EnumeratedSet(sa), Value::EnumeratedSet(sb)) = (a, b) {
        return Ok(Some(sa.0.iter().all(|elem| sb.contains(elem))));
    }

    // Integer bounds and finite entries decide inclusion independently of the proof budget.
    let integer_set = |v: &Value| match v {
        Value::Nature(Nature::Int) => true,
        Value::RangeSet(r) => matches!(r.bound_nature(), Nature::Int),
        Value::EnumeratedSet(e) => e.0.iter().all(|x| matches!(x, Value::Int(_))),
        _ => false,
    };
    if integer_set(a) && integer_set(b) {
        let answer = match (a, b) {
            (_, Value::Nature(Nature::Int)) => true,
            (Value::Nature(Nature::Int), _) => false,
            (Value::EnumeratedSet(e), _) => {
                for elem in &e.0 {
                    if !belongs(eval, elem, b, span)? {
                        return Ok(Some(false));
                    }
                }
                true
            }

            (Value::RangeSet(r), Value::RangeSet(other)) => {
                return range_subset_range(eval, r, other, span);
            }
            (Value::RangeSet(r), Value::EnumeratedSet(e)) => {
                let Some(len) = small_range_len(r, e.0.len()) else {
                    return Ok(Some(false));
                };
                let mut covered = 0;
                for elem in &e.0 {
                    if belongs(eval, elem, a, span)? {
                        covered += 1;
                    }
                }
                covered == len
            }

            _ => unreachable!(),
        };
        return Ok(Some(answer));
    }

    // TupleShape `a` vs TupleShape `b`, `_seq`, or `_seq_of(D)`
    if let Value::TupleShape(ta) = a {
        if let Some(ans) = try_subset_tuple_shape(eval, ta, b, budget.saturating_sub(1), span)? {
            return Ok(Some(ans));
        }
    }

    // `_seq_of(A)` vs `_seq`, `_seq_of(B)`, or `{[]}`/`has []` when `A` is empty
    if let Value::SeqOfSet(sa) = a {
        if matches!(b, Value::Nature(Nature::Seq)) {
            return Ok(Some(true));
        }
        if let Value::SeqOfSet(sb) = b {
            if try_subset(eval, &sa.0, &sb.0, budget.saturating_sub(1), span)? == Some(true) {
                return Ok(Some(true));
            }
        }
        if sa.0.is_empty_enumerated_set() {
            let empty = Value::Seq(Rc::from(Vec::new()));
            return Ok(Some(belongs(eval, &empty, b, span)?));
        }
    }

    // `_seq` vs `_seq_of(D)` whenever `_any ⊆ D`
    if let (Value::Nature(Nature::Seq), Value::SeqOfSet(db)) = (a, b) {
        if try_subset(
            eval,
            &Value::UniversalSet,
            &db.0,
            budget.saturating_sub(1),
            span,
        )? == Some(true)
        {
            return Ok(Some(true));
        }
    }

    // Bool vs EnumeratedSet / Bool
    if matches!(a, Value::Nature(Nature::Bool)) {
        if let Value::EnumeratedSet(sb) = b {
            return Ok(Some(
                sb.contains(&Value::Bool(true)) && sb.contains(&Value::Bool(false)),
            ));
        }
    }
    if budget == 0 {
        return Ok(None);
    }

    // EnumeratedSet `a` (small finite) vs any set `b`
    if let Value::EnumeratedSet(sa) = a {
        if sa.0.len() <= budget {
            for elem in &sa.0 {
                if !belongs(eval, elem, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }

    if let (Value::Nature(Nature::Bool), _) = (a, b) {
        let t = belongs(eval, &Value::Bool(true), b, span)?;
        let f = belongs(eval, &Value::Bool(false), b, span)?;
        return Ok(Some(t && f));
    }

    // Small EnumDef / FiniteNature `a`
    if let Value::Nature(Nature::Enum(ed)) = a {
        if ed.symbols.is_empty() {
            return Ok(Some(true));
        }
        if ed.symbols.len() <= budget {
            for sym in &ed.symbols {
                let ev = Value::EnumValue(Rc::new(EnumValue {
                    def: ed.clone(),
                    symbol: sym.clone(),
                }));
                if !belongs(eval, &ev, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }
    if let Value::Nature(Nature::Finite(fin)) = a {
        if fin.count == 0 {
            return Ok(Some(true));
        }
        if fin.count <= budget {
            for idx in 0..fin.count {
                let fv = Value::FiniteValue(Rc::new(FiniteValue {
                    nature: fin.clone(),
                    index: idx,
                }));
                if !belongs(eval, &fv, b, span)? {
                    return Ok(Some(false));
                }
            }
            return Ok(Some(true));
        }
    }

    // Nature vs Nature
    if let (Value::Nature(na), Value::Nature(nb)) = (a, b) {
        if same_nature(na, nb) {
            return Ok(Some(true));
        }
        if !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // Nature vs Trait
    if let (Value::Nature(na), Value::Trait(tr)) = (a, b) {
        if eval.registry.implements(tr, na) {
            return Ok(Some(true));
        }
        if eval.registry.is_pair_absence_permanent(tr, na) && !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // Nature vs RangeSet
    if let (Value::Nature(na), Value::RangeSet(rb)) = (a, b) {
        if same_nature(na, &rb.bound_nature()) {
            if matches!(na, Nature::Int) {
                return Ok(Some(false));
            }
            if matches!(na, Nature::Char) {
                return Ok(Some(is_full_char_range(rb)));
            }
        } else if !is_possibly_empty_nature(na) {
            return Ok(Some(false));
        }
    }

    // RangeSet vs Nature / RangeSet / small EnumeratedSet
    if let Value::RangeSet(ra) = a {
        if let Value::Nature(nb) = b {
            if same_nature(&ra.bound_nature(), nb) {
                return Ok(Some(true));
            }
            return match try_is_empty_range(eval, ra, span)? {
                Some(true) => Ok(Some(true)),
                Some(false) => Ok(Some(false)),
                None => Ok(None),
            };
        }
        if let Value::RangeSet(rb) = b {
            if try_is_empty_range(eval, ra, span)? == Some(true) {
                return Ok(Some(true));
            }
            if same_nature(&ra.bound_nature(), &rb.bound_nature()) {
                return range_subset_range(eval, ra, rb, span);
            }
            if try_is_empty_range(eval, ra, span)? == Some(false) {
                return Ok(Some(false));
            }
            return Ok(None);
        }

        // Small integer/char range against finite set `b`
        if let Some(len) = small_range_len(ra, budget) {
            let mut cursor = enumeration::start(eval, a, span)?;
            for _ in 0..len {
                if !enumeration::live(eval, &cursor, span)? {
                    break;
                }
                let item = enumeration::read(eval, &cursor, span)?;
                if !belongs(eval, &item, b, span)? {
                    return Ok(Some(false));
                }
                cursor = enumeration::advance(eval, &cursor, span)?;
            }
            return Ok(Some(true));
        }
    }

    // Small EnumeratedSet `b` vs infinite non-empty `a`
    if let Value::EnumeratedSet(sb) = b {
        if sb.0.is_empty() && is_known_non_empty(eval, a, span)? {
            return Ok(Some(false));
        }
    }

    // Shape `a` vs Shape `b`
    if let (Value::Shape(sa), Value::Shape(sb)) = (a, b) {
        if shape_subset_shape(eval, sa, sb, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // StructDef `a` vs Shape `b`
    if let (Value::Nature(Nature::Struct(def)), Value::Shape(sb)) = (a, b) {
        let shape = def.try_shape().ok_or_else(|| {
            eval.trap_error(
                "cannot inspect unresolved recursive struct-definition during Phase 1",
                span,
            )
        })?;
        if shape_subset_shape(eval, &shape, sb, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // RecursiveSet unwrapping (with cycle detection and inconclusive-pair memoization)
    if matches!(a, Value::RecursiveSet(_)) || matches!(b, Value::RecursiveSet(_)) {
        if eval
            .active_subset
            .iter()
            .any(|(sa, sb)| same(sa, a) && same(sb, b))
        {
            return Ok(None);
        }
        if eval
            .failed_subset
            .iter()
            .any(|(sa, sb, prev_budget)| *prev_budget >= budget && same(sa, a) && same(sb, b))
        {
            return Ok(None);
        }
        let is_outermost = eval.active_subset.is_empty();
        eval.active_subset.push((a.clone(), b.clone()));
        let unwrap_res = (|| -> Result<Option<bool>, Signal> {
            if let Value::RecursiveSet(rs) = a {
                let target = rs.try_target().ok_or_else(|| {
                    eval.trap_error(
                        "cannot inspect unresolved recursive set during Phase 1",
                        span,
                    )
                })?;
                if let Some(ans) = try_subset(eval, &target, b, budget - 1, span)? {
                    return Ok(Some(ans));
                }
            }
            if let Value::RecursiveSet(rs) = b {
                let target = rs.try_target().ok_or_else(|| {
                    eval.trap_error(
                        "cannot inspect unresolved recursive set during Phase 1",
                        span,
                    )
                })?;
                if let Some(ans) = try_subset(eval, a, &target, budget - 1, span)? {
                    return Ok(Some(ans));
                }
            }
            Ok(None)
        })();
        eval.active_subset.pop();
        if is_outermost {
            eval.failed_subset.clear();
        }
        match unwrap_res {
            Ok(Some(ans)) => return Ok(Some(ans)),
            Ok(None) => {
                if !is_outermost {
                    eval.failed_subset.push((a.clone(), b.clone(), budget));
                }
            }

            Err(e) => return Err(e),
        }
    }

    // PredicateSet `{ x: D | P }` vs `D`
    if let Value::PredicateSet(ps) = a {
        if try_subset(eval, ps.domain(), b, budget - 1, span)? == Some(true) {
            return Ok(Some(true));
        }
    }

    // DerefSet `@A` vs `_Dereferenceable` / `@B`
    if let Value::DerefSet(da) = a {
        if let Value::Trait(tr) = b {
            if let Some(deref_trait) = &eval.registry.dereferenceable_trait {
                if crate::model::same::same_computation(&tr.factory, &deref_trait.factory) {
                    return Ok(Some(true));
                }
            }
        }
        if let Value::DerefSet(db) = b {
            if try_subset(eval, &da.0, &db.0, budget - 1, span)? == Some(true) {
                return Ok(Some(true));
            }
        }
    }

    // Composed sets algebraic structural rules
    if let Value::ComposedSet(ca) = a {
        match ca.as_ref() {
            ComposedSet::Union(x, y) => {
                if try_subset(eval, x, b, budget - 1, span)? == Some(true)
                    && try_subset(eval, y, b, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }

            ComposedSet::Intersection(x, y) => {
                if try_subset(eval, x, b, budget - 1, span)? == Some(true)
                    || try_subset(eval, y, b, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
                if let Some(collapsed) = try_collapse_to_range(eval, a, span)? {
                    let collapsed_val = Value::RangeSet(Rc::new(collapsed));
                    if let Some(ans) = try_subset(eval, &collapsed_val, b, budget - 1, span)? {
                        return Ok(Some(ans));
                    }
                }
                if let Some(items) = small_set_values(eval, a, budget, span)? {
                    for item in items {
                        if !belongs(eval, &item, b, span)? {
                            return Ok(Some(false));
                        }
                    }
                    return Ok(Some(true));
                }
            }

            ComposedSet::Complement(_) => {}
        }
    }
    if let Value::ComposedSet(cb) = b {
        match cb.as_ref() {
            ComposedSet::Union(x, y) => {
                if try_subset(eval, a, x, budget - 1, span)? == Some(true)
                    || try_subset(eval, a, y, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }

            ComposedSet::Intersection(x, y) => {
                if try_subset(eval, a, x, budget - 1, span)? == Some(true)
                    && try_subset(eval, a, y, budget - 1, span)? == Some(true)
                {
                    return Ok(Some(true));
                }
            }

            ComposedSet::Complement(s) => {
                // `a ⊆ ~s` if `belongs_range(s, a) == AlwaysFalse` and `belongs` terminates
                if belongs_range(eval, s, a, budget - 1, span)? == BelongsRange::AlwaysFalse {
                    return Ok(Some(true));
                }
            }
        }
    }

    // Fallback via `belongs_range(b, a)` when `b` is built-in or terminating `_Set`
    if budget > 1 {
        let br = belongs_range(eval, b, a, budget - 1, span)?;
        if br == BelongsRange::AlwaysTrue && is_set_belongs_terminating(eval, b) {
            return Ok(Some(true));
        }
    }

    Ok(None)
}

fn small_finite_enumerable_len(eval: &Evaluator, set: &Value, max: usize) -> Option<usize> {
    match set {
        Value::EnumeratedSet(es) => (es.0.len() <= max).then_some(es.0.len()),
        Value::Nature(Nature::Bool) => (2 <= max).then_some(2),
        Value::Nature(Nature::Enum(ed)) => (ed.symbols.len() <= max).then_some(ed.symbols.len()),
        Value::Nature(Nature::Finite(fin)) => (fin.count <= max).then_some(fin.count),
        Value::RangeSet(rs) => small_range_len(rs, max),
        Value::ComposedSet(cs) => match cs.as_ref() {
            ComposedSet::Union(a, b) => {
                let la = small_finite_enumerable_len(eval, a, max)?;
                let lb = small_finite_enumerable_len(eval, b, max)?;
                la.checked_add(lb).filter(|&n| n <= max)
            }

            ComposedSet::Intersection(a, b) => small_finite_enumerable_len(eval, a, max)
                .filter(|_| analysis::normal_belonging_over(eval, b, a))
                .or_else(|| {
                    small_finite_enumerable_len(eval, b, max)
                        .filter(|_| analysis::normal_belonging_over(eval, a, b))
                }),
            ComposedSet::Complement(_) => None,
        },
        _ => None,
    }
}

/// Probe only a known small set. An intersection can use either certified
/// small operand for an inclusion proof regardless of its public cursor order.
fn small_set_values(
    eval: &mut Evaluator,
    set: &Value,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<Vec<Value>>, Signal> {
    if small_finite_enumerable_len(eval, set, budget).is_none() {
        return Ok(None);
    }
    match set {
        Value::ComposedSet(set) => match set.as_ref() {
            ComposedSet::Union(a, b) => {
                let Some(mut left) = small_set_values(eval, a, budget, span)? else {
                    return Ok(None);
                };
                let Some(right) = small_set_values(eval, b, budget - left.len(), span)? else {
                    return Ok(None);
                };
                left.extend(right);
                Ok(Some(left))
            }

            ComposedSet::Intersection(a, b) => {
                for (driver, test) in [(a, b), (b, a)] {
                    if analysis::normal_belonging_over(eval, test, driver) {
                        if let Some(items) = small_set_values(eval, driver, budget, span)? {
                            let mut filtered = Vec::new();
                            for item in items {
                                if belongs(eval, &item, test, span)? {
                                    filtered.push(item);
                                }
                            }
                            return Ok(Some(filtered));
                        }
                    }
                }
                Ok(None)
            }

            ComposedSet::Complement(_) => Ok(None),
        },
        Value::EnumeratedSet(set) => Ok(Some(set.0.clone())),
        _ => {
            let mut cursor = enumeration::start(eval, set, span)?;
            let mut items = Vec::new();
            while enumeration::live(eval, &cursor, span)? {
                if items.len() == budget {
                    return Ok(None);
                }
                items.push(enumeration::read(eval, &cursor, span)?);
                cursor = enumeration::advance(eval, &cursor, span)?;
            }
            Ok(Some(items))
        }
    }
}

pub(in crate::eval) fn is_set_belongs_terminating(eval: &Evaluator, set: &Value) -> bool {
    if is_universal_value(eval, set) {
        return true;
    }
    if matches!(
        set,
        Value::Nature(_) | Value::Trait(_) | Value::EnumeratedSet(_) | Value::LabelSet(_)
    ) {
        return true;
    }
    if let Value::ComposedSet(cs) = set {
        return match cs.as_ref() {
            ComposedSet::Union(a, b) | ComposedSet::Intersection(a, b) => {
                is_set_belongs_terminating(eval, a) && is_set_belongs_terminating(eval, b)
            }
            ComposedSet::Complement(inner) => is_set_belongs_terminating(eval, inner),
        };
    }
    if let Value::RangeSet(rs) = set {
        let nat = rs.bound_nature();
        if matches!(nat, Nature::Int | Nature::Char) {
            return true;
        }
        if let Some(ord_trait) = &eval.registry.orderable_trait {
            if let Some(impl_sv) = eval.registry.get_implementation(ord_trait, &nat) {
                if let Some(le_fn) = impl_sv.members.get("le") {
                    return analysis::is_terminating(eval, le_fn);
                }
            }
        }
        return false;
    }
    if let Value::DerefSet(ds) = set {
        if let Some(deref_trait) = &eval.registry.dereferenceable_trait {
            if eval.registry.is_trait_sealed(deref_trait) && is_set_belongs_terminating(eval, &ds.0)
            {
                return eval
                    .registry
                    .implementing_natures(deref_trait)
                    .iter()
                    .all(|nat| {
                        eval.registry
                            .get_implementation(deref_trait, nat)
                            .is_some_and(|sv| {
                                sv.members
                                    .get("can_deref")
                                    .is_some_and(|f| analysis::is_terminating(eval, f))
                                    && sv
                                        .members
                                        .get("deref")
                                        .is_some_and(|f| analysis::is_terminating(eval, f))
                            })
                    });
            }
        }
        return false;
    }
    if let Some(set_trait) = &eval.registry.set_trait {
        if let Some(impl_sv) = eval.registry.get_implementation(set_trait, &set.nature()) {
            if let Some(b_fn) = impl_sv.members.get("belongs") {
                return analysis::is_terminating(eval, b_fn);
            }
        }
    }
    false
}

fn shape_subset_shape(
    eval: &mut Evaluator,
    sa: &Shape,
    sb: &Shape,
    budget: usize,
    span: Option<Span>,
) -> Result<Option<bool>, Signal> {
    if budget == 0 {
        return Ok(None);
    }

    // Every field in `sb` must exist in `sa` with `sa[k] ⊆ sb[k]`.
    for (k, b_constraint) in &sb.fields {
        let Some(a_constraint) = sa.fields.get(k) else {
            return Ok(None);
        };
        if try_subset(eval, a_constraint, b_constraint, budget - 1, span)? != Some(true) {
            return Ok(None);
        }
    }

    // If `sb` has a whole-record predicate, require identical predicate when `sa` has one.
    match &sb.predicate {
        None => Ok(Some(true)),
        Some(pb) => match &sa.predicate {
            Some(pa) if crate::model::same::same_computation(pa, pb) => Ok(Some(true)),
            _ => Ok(None),
        },
    }
}

fn is_possibly_empty_nature(n: &Nature) -> bool {
    match n {
        Nature::Enum(ed) => ed.symbols.is_empty(),
        Nature::Finite(fin) => fin.count == 0,
        Nature::Struct(_) => true, // invariant could be unsatisfiable
        _ => false,
    }
}

fn is_known_non_empty(eval: &mut Evaluator, s: &Value, span: Option<Span>) -> Result<bool, Signal> {
    match s {
        Value::EnumeratedSet(es) => Ok(!es.0.is_empty()),
        Value::Nature(n) => Ok(!is_possibly_empty_nature(n)),
        Value::RangeSet(rs) => Ok(try_is_empty_range(eval, rs, span)? == Some(false)),
        Value::UniversalSet => Ok(true),
        _ => Ok(false),
    }
}
