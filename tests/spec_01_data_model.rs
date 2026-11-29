use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hasher;
use std::rc::Rc;

use chirp::model::*;
use chirp::syntax::{lex, parse, ModuleId, OriginId};
use chirp::SourceMap;

fn hash_of(v: &Value) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    same_hash(v, &mut h);
    h.finish()
}

fn int_val(n: i64) -> Value {
    Value::Int(ChirpInt::from_i64(n))
}

#[test]
fn chirp_int_boundaries_and_arithmetic() {
    let u64_max = ChirpInt::from_decimal_str("18446744073709551615").unwrap();
    let i64_max = ChirpInt::from_i64(i64::MAX);
    let i64_min = ChirpInt::from_i64(i64::MIN);

    // -i64::MIN promotes to Big, negating back returns Small(i64::MIN)
    let neg_min = i64_min.neg();
    assert!(matches!(neg_min, ChirpInt::Big(_)));
    assert_eq!(neg_min.to_string(), "9223372036854775808");
    let back = neg_min.neg();
    assert!(matches!(back, ChirpInt::Small(v) if v == i64::MIN));

    // i64::MAX + 1 + i64::MAX == u64::MAX
    let sum = i64_max.add(&ChirpInt::from_i64(1)).add(&i64_max);
    assert_eq!(sum, u64_max);

    // Huge multiplication and div_rem invariant: (a / b) * b + (a % b) == a
    let big_a = ChirpInt::from_decimal_str("1234567890123456789012345678901234567890").unwrap();
    let big_b = ChirpInt::from_decimal_str("-98765432109876543210987654321").unwrap();
    let q = big_a.div(&big_b).unwrap();
    let r = big_a.rem(&big_b).unwrap();
    assert_eq!(q.mul(&big_b).add(&r), big_a);
    assert!(big_a.div(&ChirpInt::from_i64(0)).is_none());
    assert!(big_a.rem(&ChirpInt::from_i64(0)).is_none());
}

#[test]
fn surrogate_codepoints_order_and_compare_cleanly() {
    let d800 = CodePoint::new(0xD800).unwrap();
    let dfff = CodePoint::new(0xDFFF).unwrap();
    let a = CodePoint::from_char('a');
    assert!(CodePoint::new(0x110000).is_none());
    assert!(a < d800 && d800 < dfff);

    let s1 = Value::String(ChirpString::from_codepoints(vec![a, d800, dfff]));
    let s2 = Value::String(ChirpString::from_codepoints(vec![a, d800, dfff]));
    let s3 = Value::String(ChirpString::from_codepoints(vec![a, dfff, d800]));
    assert!(same(&s1, &s2));
    assert!(!same(&s1, &s3));
    assert_eq!(hash_of(&s1), hash_of(&s2));
}

#[test]
fn nature_of_natures_does_not_recurse_infinitely() {
    let nat = Value::Nature(Nature::Nature);
    assert!(same(&nat, &nat));
    assert!(same(&Value::Nature(nat.nature()), &nat));
    assert!(!same(&nat, &Value::Nature(Nature::Int)));
    assert_eq!(hash_of(&nat), hash_of(&Value::Nature(Nature::Nature)));
}

#[test]
fn enumerated_set_and_composed_set_sameness() {
    let s1 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        int_val(1),
        int_val(2),
        int_val(3),
    ])));
    let s2 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        int_val(3),
        int_val(2),
        int_val(1),
        int_val(2),
    ])));
    assert!(same(&s1, &s2));
    assert_eq!(hash_of(&s1), hash_of(&s2));

    let singleton_1 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![int_val(1)])));
    let nested_1 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        singleton_1.clone()
    ])));
    assert!(!same(&int_val(1), &singleton_1));
    assert!(!same(&singleton_1, &nested_1));

    let range_1_3 = Value::RangeSet(Rc::new(RangeSet::two_bounded(
        int_val(1),
        int_val(3),
        RangeKind::Closed,
    )));
    assert!(!same(&s1, &range_1_3));

    // One-sided ranges: bound position, inclusivity, and bound sameness
    let le_3_a = Value::RangeSet(Rc::new(RangeSet::below(int_val(3), true)));
    let le_3_b = Value::RangeSet(Rc::new(RangeSet::below(int_val(3), true)));
    let lt_3 = Value::RangeSet(Rc::new(RangeSet::below(int_val(3), false)));
    let le_2 = Value::RangeSet(Rc::new(RangeSet::below(int_val(2), true)));
    let ge_3 = Value::RangeSet(Rc::new(RangeSet::above(int_val(3), true)));
    assert!(same(&le_3_a, &le_3_b));
    assert_eq!(hash_of(&le_3_a), hash_of(&le_3_b));
    assert!(!same(&lt_3, &le_3_a));
    assert!(!same(&lt_3, &le_2)); // coextensive on int, not same
    assert!(!same(&le_3_a, &ge_3));
    assert!(!same(&le_3_a, &range_1_3));

    // A \ B is Intersection(A, Complement(B)) == A ∩ (~B)
    let a = Value::Nature(Nature::Int);
    let b = singleton_1;
    let diff = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
        a.clone(),
        Value::ComposedSet(Rc::new(ComposedSet::Complement(b.clone()))),
    )));
    let explicit = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
        a,
        Value::ComposedSet(Rc::new(ComposedSet::Complement(b))),
    )));
    assert!(same(&diff, &explicit));

    // Empty ranges with distinct bounds are NOT the same
    let empty_r1 = Value::RangeSet(Rc::new(RangeSet::two_bounded(
        int_val(5),
        int_val(3),
        RangeKind::HalfOpen,
    )));
    let empty_r2 = Value::RangeSet(Rc::new(RangeSet::two_bounded(
        int_val(9),
        int_val(1),
        RangeKind::HalfOpen,
    )));
    assert!(!same(&empty_r1, &empty_r2));
}

#[test]
fn origin_and_components_sameness_for_structs_enums_and_lambdas() {
    let mut fields = BTreeMap::new();
    fields.insert("x".to_string(), Value::Nature(Nature::Int));
    let shape1 = Rc::new(Shape {
        fields: fields.clone(),
        predicate: None,
    });
    let mut fields_other = BTreeMap::new();
    fields_other.insert("x".to_string(), Value::Nature(Nature::Char));
    let shape2 = Rc::new(Shape {
        fields: fields_other,
        predicate: None,
    });

    let origin_a = OriginId::Ast {
        module: ModuleId(0),
        node: 1,
    };
    let origin_b = OriginId::Ast {
        module: ModuleId(0),
        node: 2,
    };

    let s_a1 = Value::Nature(Nature::Struct(Rc::new(StructDef::standard(
        origin_a,
        shape1.clone(),
        Rc::new(Record::empty()),
    ))));
    let s_a1_dup = Value::Nature(Nature::Struct(Rc::new(StructDef::standard(
        origin_a,
        shape1.clone(),
        Rc::new(Record::empty()),
    ))));
    let s_a2 = Value::Nature(Nature::Struct(Rc::new(StructDef::standard(
        origin_a,
        shape2,
        Rc::new(Record::empty()),
    ))));
    let s_b1 = Value::Nature(Nature::Struct(Rc::new(StructDef::standard(
        origin_b,
        shape1,
        Rc::new(Record::empty()),
    ))));

    assert!(same(&s_a1, &s_a1_dup));
    assert!(!same(&s_a1, &s_a2));
    assert!(!same(&s_a1, &s_b1));

    // Enums
    let syms: BTreeSet<String> = ["red".to_string(), "green".to_string()].into();
    let e_a = Rc::new(EnumDef {
        origin: origin_a,
        symbols: syms.clone(),
    });
    let e_b = Rc::new(EnumDef {
        origin: origin_b,
        symbols: syms,
    });
    assert!(same(
        &Value::EnumValue(Rc::new(EnumValue {
            def: e_a.clone(),
            symbol: "red".into()
        })),
        &Value::EnumValue(Rc::new(EnumValue {
            def: e_a.clone(),
            symbol: "red".into()
        })),
    ));
    assert!(!same(
        &Value::EnumValue(Rc::new(EnumValue {
            def: e_a,
            symbol: "red".into()
        })),
        &Value::EnumValue(Rc::new(EnumValue {
            def: e_b,
            symbol: "red".into()
        })),
    ));

    // Computations with different captures
    let mut sm = SourceMap::new();
    let fid = sm.add_file("cap.chirp", None, "1;");
    let toks = lex(fid, "1;").unwrap();
    let m = parse(ModuleId(0), &toks).unwrap();
    let body = Rc::new(m.entries.into_iter().next().unwrap());

    let c5 = Value::Computation(Rc::new(Computation::UserLambda {
        origin: origin_a,
        param_space: Rc::new(Shape::empty()),
        param_defaults: Rc::new(Record::empty()),
        param_order: vec![],
        param_names: vec![],
        captures: vec![("delta".into(), int_val(5))],
        lexical_finals: Rc::default(),
        result_constraint: None,
        body: body.clone(),
    }));
    let c5_dup = Value::Computation(Rc::new(Computation::UserLambda {
        origin: origin_a,
        param_space: Rc::new(Shape::empty()),
        param_defaults: Rc::new(Record::empty()),
        param_order: vec![],
        param_names: vec![],
        captures: vec![("delta".into(), int_val(5))],
        lexical_finals: Rc::default(),
        result_constraint: None,
        body: body.clone(),
    }));
    let c6 = Value::Computation(Rc::new(Computation::UserLambda {
        origin: origin_a,
        param_space: Rc::new(Shape::empty()),
        param_defaults: Rc::new(Record::empty()),
        param_order: vec![],
        param_names: vec![],
        captures: vec![("delta".into(), int_val(6))],
        lexical_finals: Rc::default(),
        result_constraint: None,
        body,
    }));
    assert!(same(&c5, &c5_dup));
    assert!(!same(&c5, &c6));

    // SameKey works in HashMap
    let mut map = HashMap::new();
    map.insert(SameKey(c5), "five");
    assert_eq!(map.get(&SameKey(c5_dup)), Some(&"five"));
    assert_eq!(map.get(&SameKey(c6)), None);
}

#[test]
fn dereference_set_sameness() {
    let s12 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        int_val(1),
        int_val(2),
    ])));
    let s21 = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        int_val(2),
        int_val(1),
    ])));
    let d1 = Value::DerefSet(Rc::new(chirp::model::set::DerefSet(Value::Nature(
        Nature::Int,
    ))));
    let d2 = Value::DerefSet(Rc::new(chirp::model::set::DerefSet(Value::Nature(
        Nature::Int,
    ))));
    let d3 = Value::DerefSet(Rc::new(chirp::model::set::DerefSet(Value::Nature(
        Nature::Char,
    ))));
    let d12 = Value::DerefSet(Rc::new(chirp::model::set::DerefSet(s12)));
    let d21 = Value::DerefSet(Rc::new(chirp::model::set::DerefSet(s21)));

    assert!(same(&d1, &d2));
    assert!(same(&d12, &d21));
    assert!(!same(&d1, &d3));
    assert!(!same(&d1, &Value::Nature(Nature::Int)));
    assert_eq!(hash_of(&d1), hash_of(&d2));
    assert_eq!(hash_of(&d12), hash_of(&d21));
    assert_eq!(d1.to_string(), "@int");
}
