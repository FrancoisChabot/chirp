use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::{analysis, call, sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, ChirpInt, ChirpString, ComposedSet, Computation, EnumeratedSet, NativeId, Nature,
    PredicateSet, RangeKind, RangeSet, Record, ResultConstraint, Shape, Signature, StructDef,
    StructValue, Trait, TraitRegistry, Value,
};
use crate::syntax::OriginId;

fn shape_fields(fields: &[(&str, Value)]) -> Rc<Shape> {
    let mut map = BTreeMap::new();
    for (k, v) in fields {
        map.insert((*k).to_string(), v.clone());
    }
    Rc::new(Shape {
        fields: map,
        predicate: None,
    })
}

pub(crate) fn native_fn(
    id: NativeId,
    origin_num: u32,
    fields: &[(&str, Value)],
    defaults: &[(&str, Value)],
) -> Value {
    native_fn_pos(id, origin_num, fields, &[], defaults)
}

pub(crate) fn native_fn_pos(
    id: NativeId,
    origin_num: u32,
    fields: &[(&str, Value)],
    order: &[&str],
    defaults: &[(&str, Value)],
) -> Value {
    let mut def_map = BTreeMap::new();
    for (k, v) in defaults {
        def_map.insert((*k).to_string(), v.clone());
    }
    Value::Computation(Rc::new(Computation::Native {
        id,
        origin: OriginId::Builtin(origin_num),
        param_space: shape_fields(fields),
        param_defaults: Rc::new(Record(def_map)),
        param_order: order.iter().map(|s| (*s).to_string()).collect(),
        captures: Vec::new(),
    }))
}

fn native_comp(id: NativeId, origin: OriginId, fields: &[(&str, Value)]) -> Rc<Computation> {
    Rc::new(Computation::Native {
        id,
        origin,
        param_space: shape_fields(fields),
        param_defaults: Rc::new(Record::empty()),
        param_order: Vec::new(),
        captures: Vec::new(),
    })
}

fn predicate_set(id: NativeId, origin_num: u32) -> Value {
    let ps = shape_fields(&[("v", Value::UniversalSet)]);
    let shape = Rc::new(Shape {
        fields: ps.fields.clone(),
        predicate: Some(native_comp(
            id,
            OriginId::Builtin(origin_num),
            &[("v", Value::UniversalSet)],
        )),
    });
    Value::PredicateSet(Rc::new(PredicateSet { shape }))
}

/// Builds the `_Set` interface struct-definition for `self_nat`.
pub fn make_set_interface(self_nat: &Nature, set_trait: &Rc<Trait>) -> Rc<StructDef> {
    let predicates = predicate_set(NativeId::ComputeIsPredicate, 29);
    let range_producers = predicate_set(NativeId::ComputeIsRangeProducer, 30);

    let bool_outcomes = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        Value::Bool(true),
        Value::Bool(false),
    ])));
    let belongs_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[
            ("self", Value::Nature(self_nat.clone())),
            ("v", Value::UniversalSet),
        ]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(bool_outcomes)),
    }));
    let belongs_constraint = Value::ComposedSet(Rc::new(crate::model::ComposedSet::Intersection(
        predicates,
        belongs_sig,
    )));

    let br_outcomes = Value::EnumeratedSet(Rc::new(EnumeratedSet::from_values(vec![
        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(true)]))),
        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Bool(false)]))),
        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![
            Value::Bool(true),
            Value::Bool(false),
        ]))),
    ])));
    let belongs_range_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[
            ("self", Value::Nature(self_nat.clone())),
            ("candidates", Value::Trait(set_trait.clone())),
        ]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(br_outcomes)),
    }));
    let belongs_range_constraint = Value::ComposedSet(Rc::new(
        crate::model::ComposedSet::Intersection(range_producers, belongs_range_sig),
    ));

    let shape = shape_fields(&[
        ("belongs", belongs_constraint),
        ("belongs_range", belongs_range_constraint),
    ]);
    Rc::new(StructDef::standard(
        OriginId::INTRINSIC_SET_INTERFACE,
        shape,
        Rc::new(Record::empty()),
    ))
}

/// Builds the `_Callable` interface struct-definition for `self_nat`.
pub fn make_callable_interface(self_nat: &Nature, set_trait: &Rc<Trait>) -> Rc<StructDef> {
    let pure_fn = predicate_set(NativeId::ComputeIsPure, 27);
    let set_val = Value::Trait(set_trait.clone());

    let ps_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[("self", Value::Nature(self_nat.clone()))]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(Value::Nature(Nature::Shape))),
    }));
    let pd_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[("self", Value::Nature(self_nat.clone()))]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(Value::Nature(Nature::Record))),
    }));
    let po_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[("self", Value::Nature(self_nat.clone()))]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(Value::SeqOfSet(Rc::new(
            crate::model::SeqOfSet(Value::Nature(Nature::LabelSet)),
        )))),
    }));
    let rs_sig = Value::Signature(Rc::new(Signature {
        input: shape_fields(&[
            ("self", Value::Nature(self_nat.clone())),
            ("params", set_val.clone()),
        ]),
        param_order: vec!["self".to_string()],
        result: Some(ResultConstraint::Fixed(set_val)),
    }));

    let invoke_fields = shape_fields(&[
        ("self", Value::Nature(self_nat.clone())),
        ("params", Value::UniversalSet),
    ]);
    let invoke_pred = native_comp(
        NativeId::IntrinsicCallableInvokePred,
        OriginId::INTRINSIC_CALLABLE_INVOKE_PRED,
        &[
            ("self", Value::Nature(self_nat.clone())),
            ("params", Value::UniversalSet),
        ],
    );
    let invoke_sig = Value::Signature(Rc::new(Signature {
        input: Rc::new(Shape {
            fields: invoke_fields.fields.clone(),
            predicate: Some(invoke_pred),
        }),
        param_order: vec!["self".to_string()],
        result: None,
    }));

    let shape = shape_fields(&[
        (
            "param_space",
            Value::ComposedSet(Rc::new(crate::model::ComposedSet::Intersection(
                pure_fn.clone(),
                ps_sig,
            ))),
        ),
        (
            "param_defaults",
            Value::ComposedSet(Rc::new(crate::model::ComposedSet::Intersection(
                pure_fn.clone(),
                pd_sig,
            ))),
        ),
        (
            "param_order",
            Value::ComposedSet(Rc::new(crate::model::ComposedSet::Intersection(
                pure_fn.clone(),
                po_sig,
            ))),
        ),
        (
            "result_space",
            Value::ComposedSet(Rc::new(crate::model::ComposedSet::Intersection(
                pure_fn, rs_sig,
            ))),
        ),
        ("invoke", invoke_sig),
    ]);
    let mut defaults = BTreeMap::new();
    defaults.insert(
        "param_order".to_string(),
        native_fn_pos(
            NativeId::CallableDefaultParamOrder,
            93,
            &[("self", Value::Nature(self_nat.clone()))],
            &["self"],
            &[],
        ),
    );
    Rc::new(StructDef::standard(
        OriginId::INTRINSIC_CALLABLE_INTERFACE,
        shape,
        Rc::new(Record(defaults)),
    ))
}

pub fn fresh_origin_sentinel() -> Value {
    Value::FiniteValue(Rc::new(crate::model::FiniteValue {
        nature: Rc::new(crate::model::FiniteNature {
            id: crate::model::MintId::FRESH_ORIGIN_SENTINEL,
            count: 1,
        }),
        index: 0,
    }))
}

pub fn absent_invariant_sentinel() -> Value {
    Value::FiniteValue(Rc::new(crate::model::FiniteValue {
        nature: Rc::new(crate::model::FiniteNature {
            id: crate::model::MintId::ABSENT_INVARIANT_SENTINEL,
            count: 1,
        }),
        index: 0,
    }))
}

pub fn origin_param_constraint() -> Value {
    Value::ComposedSet(Rc::new(crate::model::ComposedSet::Union(
        Value::Nature(Nature::Origin),
        Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![fresh_origin_sentinel()]))),
    )))
}

/// Initializes intrinsic `_Set` and `_Callable` traits and their non-overridable built-in implementations.
pub fn init_intrinsic_traits(registry: &mut TraitRegistry) {
    let set_trait = Rc::new(Trait {
        origin: OriginId::INTRINSIC_SET_TRAIT,
        factory: native_comp(
            NativeId::IntrinsicSetInterfaceFactory,
            OriginId::INTRINSIC_SET_FACTORY,
            &[("Self", Value::Nature(Nature::Nature))],
        ),
    });
    let callable_trait = Rc::new(Trait {
        origin: OriginId::INTRINSIC_CALLABLE_TRAIT,
        factory: native_comp(
            NativeId::IntrinsicCallableInterfaceFactory,
            OriginId::INTRINSIC_CALLABLE_FACTORY,
            &[("Self", Value::Nature(Nature::Nature))],
        ),
    });
    registry.set_trait = Some(set_trait.clone());
    registry.callable_trait = Some(callable_trait.clone());
    registry.exclude_pair(&callable_trait, &Nature::TraitDispatcher);

    let mut set_natures = Nature::all_builtin_set_natures().to_vec();
    set_natures.push(Nature::Nature);
    set_natures.push(Nature::Trait);

    for nat in set_natures {
        let iface = make_set_interface(&nat, &set_trait);
        registry.cache_interface(&set_trait, &nat, iface.clone());
        let belongs_fn = native_fn_pos(
            NativeId::BuiltinSetBelongs,
            50,
            &[
                ("self", Value::Nature(nat.clone())),
                ("v", Value::UniversalSet),
            ],
            &["self"],
            &[],
        );
        let belongs_range_fn = native_fn_pos(
            NativeId::BuiltinSetBelongsRange,
            51,
            &[
                ("self", Value::Nature(nat.clone())),
                ("candidates", Value::Trait(set_trait.clone())),
            ],
            &["self"],
            &[],
        );
        let mut members = BTreeMap::new();
        members.insert("belongs".to_string(), belongs_fn);
        members.insert("belongs_range".to_string(), belongs_range_fn);
        registry.insert_implementation(
            &set_trait,
            &nat,
            Rc::new(StructValue {
                def: iface,
                members,
            }),
        );
    }

    // `_Callable` on `_lambda` (`Nature::Computation`)
    {
        let nat = Nature::Computation;
        let iface = make_callable_interface(&nat, &set_trait);
        registry.cache_interface(&callable_trait, &nat, iface.clone());
        let mut members = BTreeMap::new();
        members.insert(
            "param_space".to_string(),
            native_fn_pos(
                NativeId::ComputeLambdaParamSpace,
                31,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "param_defaults".to_string(),
            native_fn_pos(
                NativeId::ComputeLambdaParamDefaults,
                32,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "param_order".to_string(),
            native_fn_pos(
                NativeId::ComputeLambdaParamOrder,
                91,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "result_space".to_string(),
            native_fn_pos(
                NativeId::ComputeLambdaResultSpace,
                33,
                &[
                    ("self", Value::Nature(nat.clone())),
                    ("params", Value::Trait(set_trait.clone())),
                ],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "invoke".to_string(),
            native_fn_pos(
                NativeId::ComputeInvoke,
                24,
                &[
                    ("self", Value::Nature(nat.clone())),
                    ("params", Value::UniversalSet),
                ],
                &["self"],
                &[],
            ),
        );
        registry.insert_implementation(
            &callable_trait,
            &nat,
            Rc::new(StructValue {
                def: iface,
                members,
            }),
        );
    }

    // `_Callable` on `_nature` (`Nature::Nature`)
    {
        let nat = Nature::Nature;
        let iface = make_callable_interface(&nat, &set_trait);
        registry.cache_interface(&callable_trait, &nat, iface.clone());
        let mut members = BTreeMap::new();
        members.insert(
            "param_space".to_string(),
            native_fn_pos(
                NativeId::NaturesConstructionArgs,
                15,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "param_defaults".to_string(),
            native_fn_pos(
                NativeId::NaturesConstructionDefaults,
                16,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "param_order".to_string(),
            native_fn_pos(
                NativeId::NaturesConstructionOrder,
                92,
                &[("self", Value::Nature(nat.clone()))],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "result_space".to_string(),
            native_fn_pos(
                NativeId::NaturesResultSpace,
                46,
                &[
                    ("self", Value::Nature(nat.clone())),
                    ("params", Value::Trait(set_trait.clone())),
                ],
                &["self"],
                &[],
            ),
        );
        members.insert(
            "invoke".to_string(),
            native_fn_pos(
                NativeId::NaturesConstruct,
                17,
                &[
                    ("self", Value::Nature(nat.clone())),
                    ("params", Value::UniversalSet),
                ],
                &["self"],
                &[],
            ),
        );
        registry.insert_implementation(
            &callable_trait,
            &nat,
            Rc::new(StructValue {
                def: iface,
                members,
            }),
        );
    }
}

/// Builds the `_import(pos key: string, format: string = "chirp")` computation seeded into boot scope.
pub fn make_import_value() -> Value {
    native_fn_pos(
        NativeId::Import,
        1,
        &[
            ("key", Value::Nature(Nature::String)),
            ("format", Value::Nature(Nature::String)),
        ],
        &["key"],
        &[("format", Value::String(ChirpString::from_str("chirp")))],
    )
}

pub(crate) fn dependent_signature_factory() -> Value {
    native_fn(
        NativeId::ComputeMakeDependentSignature,
        97,
        &[
            ("input", Value::Nature(Nature::Shape)),
            ("result_fn", Value::Nature(Nature::Computation)),
            (
                "order",
                Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
                    Nature::LabelSet,
                )))),
            ),
        ],
        &[("order", Value::Seq(Rc::from(Vec::new())))],
    )
}

/// Resolves a `__chirp_boot` intrinsic key.
pub fn resolve_boot_intrinsic(
    eval: &mut Evaluator,
    key: &str,
    span: Option<Span>,
) -> Result<Value, Signal> {
    let u = Value::UniversalSet;
    let nat = Value::Nature(Nature::Nature);
    let tr = Value::Nature(Nature::Trait);
    let lam = Value::Nature(Nature::Computation);
    let b = Value::Nature(Nature::Bool);
    let i = Value::Nature(Nature::Int);
    let ch = Value::Nature(Nature::Char);
    let set_c = eval
        .registry
        .set_trait
        .as_ref()
        .map(|t| Value::Trait(t.clone()))
        .unwrap_or_else(|| u.clone());

    let val = match key {
        "system.register" => native_fn(
            NativeId::SystemRegister,
            10,
            &[("key", Value::Nature(Nature::String)), ("value", u.clone())],
            &[],
        ),
        "values.same" => native_fn(
            NativeId::ValuesSame,
            11,
            &[("left", u.clone()), ("right", u.clone())],
            &[],
        ),
        "values.empty_record" => Value::Record(Rc::new(Record::empty())),
        "natures.nature_of" => {
            native_fn_pos(NativeId::NaturesNatureOf, 12, &[("v", u.clone())], &["v"], &[])
        }
        "natures.mint_finite" => native_fn_pos(
            NativeId::NaturesMintFinite,
            13,
            &[("count", i.clone())],
            &["count"],
            &[],
        ),
        "natures.kind_enum" => Value::Nature(Nature::Enum(Nature::kind_enum())),
        "natures.kind" => native_fn_pos(
            NativeId::NaturesNatureKind,
            94,
            &[("n", nat.clone())],
            &["n"],
            &[],
        ),
        "natures.seq" => Value::Nature(Nature::Seq),
        "natures.origin" => Value::Nature(Nature::Origin),
        "origins.mint" => native_fn(NativeId::OriginsMint, 81, &[], &[]),
        "shapes.make" => native_fn(
            NativeId::ShapesMake,
            82,
            &[
                ("fields", Value::Nature(Nature::Record)),
                ("invariant", u.clone()),
            ],
            &[("invariant", absent_invariant_sentinel())],
        ),
        "natures.make_struct" => native_fn(
            NativeId::NaturesMakeStruct,
            83,
            &[
                ("shape", Value::Nature(Nature::Shape)),
                ("defaults", Value::Nature(Nature::Record)),
                (
                    "order",
                    Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
                        Nature::LabelSet,
                    )))),
                ),
                ("origin", origin_param_constraint()),
            ],
            &[
                ("defaults", Value::Record(Rc::new(Record::empty()))),
                ("order", Value::Seq(Rc::from(Vec::new()))),
                ("origin", fresh_origin_sentinel()),
            ],
        ),
        "natures.make_enum" => native_fn(
            NativeId::NaturesMakeEnum,
            84,
            &[
                ("symbols", set_c.clone()),
                ("origin", origin_param_constraint()),
            ],
            &[("origin", fresh_origin_sentinel())],
        ),
        "natures.construction_args" => native_fn(
            NativeId::NaturesConstructionArgs,
            15,
            &[("nature", nat.clone())],
            &[],
        ),
        "natures.construction_defaults" => native_fn(
            NativeId::NaturesConstructionDefaults,
            16,
            &[("nature", nat.clone())],
            &[],
        ),
        "natures.construct" => native_fn(
            NativeId::NaturesConstruct,
            17,
            &[("nature", nat.clone()), ("params", u.clone())],
            &[],
        ),
        "traits.set" => Value::Trait(
            eval.registry
                .set_trait
                .clone()
                .expect("intrinsic `_Set` trait must be initialized"),
        ),
        "traits.callable" => Value::Trait(
            eval.registry
                .callable_trait
                .clone()
                .expect("intrinsic `_Callable` trait must be initialized"),
        ),
        "traits.make" => native_fn_pos(
            NativeId::TraitsMake,
            18,
            &[
                ("factory", u.clone()),
                ("origin", origin_param_constraint()),
            ],
            &["factory"],
            &[("origin", fresh_origin_sentinel())],
        ),
        "traits.interface" => native_fn_pos(
            NativeId::TraitsInterface,
            19,
            &[("trait", tr.clone())],
            &["trait"],
            &[],
        ),
        "traits.implement" => native_fn(
            NativeId::TraitsImplement,
            20,
            &[
                ("trait", tr.clone()),
                ("on", nat.clone()),
                ("impl", u.clone()),
            ],
            &[],
        ),
        "traits.seal" => native_fn_pos(
            NativeId::TraitsSeal,
            21,
            &[("trait", tr.clone())],
            &["trait"],
            &[],
        ),
        "traits.exclude" => native_fn(
            NativeId::TraitsExclude,
            66,
            &[("trait", tr.clone()), ("on", nat.clone())],
            &[],
        ),
        "traits.implements" => native_fn(
            NativeId::TraitsImplements,
            22,
            &[("trait", tr.clone()), ("nature", nat.clone())],
            &[],
        ),
        "traits.implementation" => native_fn(
            NativeId::TraitsImplementation,
            23,
            &[("trait", tr.clone()), ("nature", nat.clone())],
            &[],
        ),
        "compute.invoke" => native_fn(
            NativeId::ComputeInvoke,
            24,
            &[("self", lam.clone()), ("params", u.clone())],
            &[],
        ),
        "compute.param_space" => {
            native_fn(NativeId::ComputeParamSpace, 25, &[("self", u.clone())], &[])
        }
        "compute.promise" => native_fn_pos(
            NativeId::ComputePromise,
            26,
            &[("cond", b.clone())],
            &["cond"],
            &[],
        ),
        "compute.panic" => native_fn_pos(
            NativeId::ComputePanic,
            89,
            &[("message", Value::Nature(Nature::String))],
            &["message"],
            &[(
                "message",
                Value::String(crate::model::ChirpString::from_str("explicit panic")),
            )],
        ),
        "compute.is_pure" => native_fn_pos(
            NativeId::ComputeIsPure,
            27,
            &[("v", u.clone())],
            &["v"],
            &[],
        ),
        "compute.is_terminating" => native_fn_pos(
            NativeId::ComputeIsTerminating,
            28,
            &[("v", u.clone())],
            &["v"],
            &[],
        ),
        "compute.predicates" => {
            let pred_fn = native_fn(NativeId::ComputeIsPredicate, 29, &[("v", u.clone())], &[]);
            let Value::Computation(comp) = pred_fn else {
                unreachable!()
            };
            let _ = comp;
            // Construct `{ v | is_predicate(v) }` as a PredicateSet backed by ComputeIsPredicate.
            let shape = Rc::new(Shape {
                fields: shape_fields(&[("v", u.clone())]).fields.clone(),
                predicate: Some(Rc::new(Computation::Native {
                    id: NativeId::ComputeIsPredicate,
                    origin: OriginId::Builtin(29),
                    param_space: shape_fields(&[("v", u.clone())]),
                    param_defaults: Rc::new(Record::empty()),
                    param_order: Vec::new(),
                    captures: Vec::new(),
                })),
            });
            Value::PredicateSet(Rc::new(PredicateSet { shape }))
        }
        "compute.range_producers" => {
            let shape = Rc::new(Shape {
                fields: shape_fields(&[("v", u.clone())]).fields.clone(),
                predicate: Some(Rc::new(Computation::Native {
                    id: NativeId::ComputeIsRangeProducer,
                    origin: OriginId::Builtin(30),
                    param_space: shape_fields(&[("v", u.clone())]),
                    param_defaults: Rc::new(Record::empty()),
                    param_order: Vec::new(),
                    captures: Vec::new(),
                })),
            });
            Value::PredicateSet(Rc::new(PredicateSet { shape }))
        }
        "compute.lambda_param_space" => native_fn_pos(
            NativeId::ComputeLambdaParamSpace,
            31,
            &[("self", lam.clone())],
            &["self"],
            &[],
        ),
        "compute.lambda_param_defaults" => native_fn_pos(
            NativeId::ComputeLambdaParamDefaults,
            32,
            &[("self", lam.clone())],
            &["self"],
            &[],
        ),
        "compute.lambda_result_space" => native_fn_pos(
            NativeId::ComputeLambdaResultSpace,
            33,
            &[("self", lam.clone()), ("params", set_c.clone())],
            &["self"],
            &[],
        ),
        "compute.make_signature" => native_fn(
            NativeId::ComputeMakeSignature,
            47,
            &[
                ("input", Value::Nature(Nature::Shape)),
                ("result", set_c),
                (
                    "order",
                    Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
                        Nature::LabelSet,
                    )))),
                ),
            ],
            &[("order", Value::Seq(Rc::from(Vec::new())))],
        ),
        "compute.make_dependent_signature" => dependent_signature_factory(),
        "compute.make_procedure_signature" => native_fn(
            NativeId::ComputeMakeProcedureSignature,
            48,
            &[
                ("input", Value::Nature(Nature::Shape)),
                (
                    "order",
                    Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
                        Nature::LabelSet,
                    )))),
                ),
            ],
            &[("order", Value::Seq(Rc::from(Vec::new())))],
        ),
        "sets.any" => Value::UniversalSet,
        "sets.natures_in_set" => native_fn_pos(
            NativeId::SetsNaturesInSet,
            34,
            &[("s", u.clone())],
            &["s"],
            &[],
        ),
        "sets.enumerable" => native_fn_pos(
            NativeId::SetsEnumerable,
            35,
            &[("v", u.clone())],
            &["v"],
            &[],
        ),
        "sets.finite" => native_fn_pos(NativeId::SetsFinite, 36, &[("v", u.clone())], &["v"], &[]),
        "cursor.can_advance" => native_fn_pos(
            NativeId::CursorCanAdvance,
            101,
            &[("self", u.clone())],
            &["self"],
            &[],
        ),
        "sets.is_set" => native_fn_pos(NativeId::SetsIsSet, 38, &[("v", u.clone())], &["v"], &[]),
        "natures.range" => Value::Nature(Nature::RangeSet),
        "sets.describe_range" => native_fn_pos(
            NativeId::SetsDescribeRange,
            95,
            &[("r", Value::Nature(Nature::RangeSet))],
            &["r"],
            &[],
        ),
        "math.int_le" => native_fn_pos(
            NativeId::MathIntLe,
            42,
            &[("left", i.clone()), ("right", i.clone())],
            &["left", "right"],
            &[],
        ),
        "math.char_le" => native_fn_pos(
            NativeId::MathCharLe,
            43,
            &[("left", ch.clone()), ("right", ch)],
            &["left", "right"],
            &[],
        ),
        "math.string_le" => native_fn_pos(
            NativeId::MathStringLe,
            70,
            &[
                ("left", Value::Nature(Nature::String)),
                ("right", Value::Nature(Nature::String)),
            ],
            &["left", "right"],
            &[],
        ),
        "math.int_add" => native_fn_pos(
            NativeId::MathIntAdd,
            44,
            &[("self", i.clone()), ("rhs", i.clone())],
            &["self", "rhs"],
            &[],
        ),
        "math.int_sub" => native_fn_pos(
            NativeId::MathIntSub,
            45,
            &[("self", i.clone()), ("rhs", i.clone())],
            &["self", "rhs"],
            &[],
        ),
        "math.int_mul" => native_fn_pos(
            NativeId::MathIntMul,
            85,
            &[("self", i.clone()), ("rhs", i.clone())],
            &["self", "rhs"],
            &[],
        ),
        "math.int_div" => {
            let zero_set = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Int(
                ChirpInt::from_i64(0),
            )])));
            let nonzero_int = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                i.clone(),
                Value::ComposedSet(Rc::new(ComposedSet::Complement(zero_set))),
            )));
            native_fn_pos(
                NativeId::MathIntDiv,
                86,
                &[("self", i.clone()), ("rhs", nonzero_int)],
                &["self", "rhs"],
                &[],
            )
        }
        "math.int_rem" => {
            let zero_set = Value::EnumeratedSet(Rc::new(EnumeratedSet(vec![Value::Int(
                ChirpInt::from_i64(0),
            )])));
            let nonzero_int = Value::ComposedSet(Rc::new(ComposedSet::Intersection(
                i.clone(),
                Value::ComposedSet(Rc::new(ComposedSet::Complement(zero_set))),
            )));
            native_fn_pos(
                NativeId::MathIntRem,
                87,
                &[("self", i.clone()), ("rhs", nonzero_int)],
                &["self", "rhs"],
                &[],
            )
        }
        "math.int_neg" => native_fn_pos(NativeId::MathIntNeg, 88, &[("self", i)], &["self"], &[]),
        "str.len" => native_fn_pos(
            NativeId::StrLen,
            71,
            &[("src", Value::Nature(Nature::String))],
            &["src"],
            &[],
        ),
        "str.can_index" => native_fn_pos(
            NativeId::StrCanIndex,
            72,
            &[
                ("self", Value::Nature(Nature::String)),
                ("index", u.clone()),
            ],
            &["self", "index"],
            &[],
        ),
        "str.index" => native_fn_pos(
            NativeId::StrIndex,
            73,
            &[
                ("self", Value::Nature(Nature::String)),
                ("index", u.clone()),
            ],
            &["self", "index"],
            &[],
        ),
        "str.slice" => native_fn(
            NativeId::StrSlice,
            74,
            &[
                ("src", Value::Nature(Nature::String)),
                ("start", i.clone()),
                ("end", i),
            ],
            &[],
        ),
        "seq.can_index" => native_fn_pos(
            NativeId::SeqCanIndex,
            75,
            &[("self", Value::Nature(Nature::Seq)), ("index", u.clone())],
            &["self", "index"],
            &[],
        ),
        "seq.index" => native_fn_pos(
            NativeId::SeqIndex,
            76,
            &[("self", Value::Nature(Nature::Seq)), ("index", u.clone())],
            &["self", "index"],
            &[],
        ),
        "seq.len" => native_fn_pos(
            NativeId::SeqLen,
            89,
            &[("s", Value::Nature(Nature::Seq))],
            &["s"],
            &[],
        ),
        "seq.of" => native_fn_pos(
            NativeId::SeqOf,
            90,
            &[("elem", set_c)],
            &["elem"],
            &[],
        ),
        "io.print" => native_fn_pos(NativeId::IoPrint, 39, &[("v", u.clone())], &["v"], &[]),
        "io.write" => native_fn_pos(NativeId::IoWrite, 40, &[("v", u.clone())], &["v"], &[]),
        "io.input" => native_fn(NativeId::IoInput, 41, &[], &[]),
        "testing.expect" => {
            native_fn_pos(NativeId::TestingExpect, 60, &[("cond", b)], &["cond"], &[])
        }
        "testing.expect_stdout" => native_fn_pos(
            NativeId::TestingExpectStdout,
            61,
            &[("text", Value::Nature(Nature::String))],
            &["text"],
            &[],
        ),
        "testing.expect_stderr" => native_fn_pos(
            NativeId::TestingExpectStderr,
            62,
            &[("text", Value::Nature(Nature::String))],
            &["text"],
            &[],
        ),
        "testing.expect_exit" => {
            let u8_set = eval
                .env
                .get("u8")
                .map(|binding| binding.value.clone())
                .unwrap_or_else(|| {
                    Value::RangeSet(Rc::new(RangeSet::two_bounded(
                        Value::Int(ChirpInt::from_i64(0)),
                        Value::Int(ChirpInt::from_i64(255)),
                        RangeKind::Closed,
                    )))
                });
            native_fn_pos(
                NativeId::TestingExpectExit,
                63,
                &[("code", u8_set)],
                &["code"],
                &[],
            )
        }
        "testing.expect_test_failure" => {
            native_fn(NativeId::TestingExpectTestFailure, 64, &[], &[])
        }
        "testing.expect_warning" => native_fn_pos(
            NativeId::TestingExpectWarning,
            66,
            &[("code", Value::Nature(Nature::String))],
            &["code"],
            &[],
        ),
        "testing.inject_stdin" => native_fn_pos(
            NativeId::TestingInjectStdin,
            65,
            &[("text", Value::Nature(Nature::String))],
            &["text"],
            &[],
        ),
        other => {
            return Err(
                eval.trap_error(format!("unknown `__chirp_boot` intrinsic `{other}`"), span)
            );
        }
    };
    Ok(val)
}

/// Executes `_import(key=..., format=...)`.
pub fn exec_import(
    eval: &mut Evaluator,
    key: &str,
    format: &str,
    span: Option<Span>,
) -> EvalResult {
    match format {
        "__chirp_boot" => {
            if !eval.modules.is_boot_site(span) {
                return Err(eval.trap_error(
                    "`_import` with format `\"__chirp_boot\"` is restricted to bootstrap files",
                    span,
                ));
            }
            resolve_boot_intrinsic(eval, key, span).map(Completion::Value)
        }
        "chirp" => eval.import_chirp_module(key, span).map(Completion::Value),
        other => Err(eval.trap_error(format!("unsupported `_import` format `{other}`"), span)),
    }
}

/// Handles `system.register(key=..., value=...)`.
pub fn exec_system_register(
    eval: &mut Evaluator,
    key: &str,
    value: Value,
    span: Option<Span>,
) -> EvalResult {
    if !eval.modules.is_boot_site(span) {
        return Err(eval.trap_error("system registration requires a bootstrap site", span));
    }
    match key {
        "traits.cursor" | "traits.enumerable" => {
            let Value::Trait(protocol) = value else {
                return Err(eval.trap_error(format!("`{key}` must be a trait"), span));
            };
            if key == "traits.cursor" {
                eval.registry.cursor_trait = Some(protocol);
            } else {
                eval.registry.enumerable_trait = Some(protocol);
                install_builtin_enumeration(eval, span)?;
            }
            Ok(Completion::NoValue)
        }
        "traits.orderable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.orderable` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.orderable_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.add" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.add` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.add_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.sub" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.sub` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.sub_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.mul" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.mul` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.mul_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.div" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.div` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.div_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.rem" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.rem` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.rem_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.neg" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.neg` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.neg_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.dereferenceable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!(
                        "`traits.dereferenceable` must be a trait, got {}",
                        value.nature()
                    ),
                    span,
                ));
            };
            eval.registry.dereferenceable_trait = Some(tr);
            Ok(Completion::NoValue)
        }
        "traits.indexable" => {
            let Value::Trait(tr) = value else {
                return Err(eval.trap_error(
                    format!("`traits.indexable` must be a trait, got {}", value.nature()),
                    span,
                ));
            };
            eval.registry.indexable_trait = Some(tr.clone());
            let iface = eval.resolve_interface(&tr, &Nature::Trait, span)?;
            let can_fn = native_fn_pos(
                NativeId::TraitCanIndex,
                79,
                &[
                    ("self", Value::Nature(Nature::Trait)),
                    ("index", Value::UniversalSet),
                ],
                &["self", "index"],
                &[],
            );
            let index_fn = native_fn_pos(
                NativeId::TraitIndex,
                80,
                &[
                    ("self", Value::Nature(Nature::Trait)),
                    ("index", Value::UniversalSet),
                ],
                &["self", "index"],
                &[],
            );
            let mut members = BTreeMap::new();
            members.insert("can_index".to_string(), can_fn);
            members.insert("index".to_string(), index_fn);
            eval.registry.insert_implementation(
                &tr,
                &Nature::Trait,
                Rc::new(StructValue {
                    def: iface,
                    members,
                }),
            );
            Ok(Completion::NoValue)
        }
        other => Err(eval.trap_error(format!("unknown `system.register` key `{other}`"), span)),
    }
}

/// The bootstrap fixes these implementations before exposing the protocols.
fn install_builtin_enumeration(eval: &mut Evaluator, span: Option<Span>) -> Result<(), Signal> {
    let enumerable = eval.registry.enumerable_trait.clone().unwrap();
    let cursor = eval.registry.cursor_trait.clone().ok_or_else(|| {
        eval.trap_error("`_Cursor` must be registered before `_Enumerable`", span)
    })?;
    let deref = eval.registry.dereferenceable_trait.clone().ok_or_else(|| {
        eval.trap_error(
            "`_Dereferenceable` must be registered before `_Enumerable`",
            span,
        )
    })?;

    let mut register =
        |protocol: &Rc<Trait>, receiver: Nature, operations: &[(&str, NativeId, u32)]| {
            let def = eval.resolve_interface(protocol, &receiver, span)?;
            let members = operations
                .iter()
                .map(|(name, id, origin)| {
                    let callable = native_fn_pos(
                        *id,
                        *origin,
                        &[("self", Value::Nature(receiver.clone()))],
                        &["self"],
                        &[],
                    );
                    (name.to_string(), callable)
                })
                .collect();
            eval.registry.insert_implementation(
                protocol,
                &receiver,
                Rc::new(StructValue { def, members }),
            );
            Ok::<(), Signal>(())
        };
    register(
        &cursor,
        Nature::EnumerationCursor,
        &[("next", NativeId::BuiltinCursorNext, 102)],
    )?;
    register(
        &deref,
        Nature::EnumerationCursor,
        &[
            ("can_deref", NativeId::BuiltinCursorCanDeref, 103),
            ("deref", NativeId::BuiltinCursorDeref, 104),
        ],
    )?;
    for source in [
        Nature::Seq,
        Nature::String,
        Nature::EnumeratedSet,
        Nature::Nature,
        Nature::RangeSet,
        Nature::PredicateSet,
        Nature::ComposedSet,
        Nature::TupleShape,
        Nature::SeqOfSet,
    ] {
        register(
            &enumerable,
            source,
            &[
                ("can_enumerate", NativeId::EnumerationCan, 105),
                ("is_finite", NativeId::EnumerationFinite, 106),
                ("start", NativeId::EnumerationStart, 107),
            ],
        )?;
    }
    Ok(())
}

pub fn exec_mint_finite(eval: &mut Evaluator, count_val: &Value, span: Option<Span>) -> EvalResult {
    let Value::Int(ci) = count_val else {
        return Err(eval.trap_error(
            format!(
                "`_mint_finite` expects an `int`, got {}",
                count_val.nature()
            ),
            span,
        ));
    };
    let Some(count) = ci.to_usize_checked() else {
        return Err(eval.trap_error(
            format!("`_mint_finite` count {ci} must be a non-negative machine-sized integer"),
            span,
        ));
    };
    let (nat, vals) = eval.mint_finite(count, span);
    let def = eval.get_mint_finite_result_def();
    let mut members = BTreeMap::new();
    members.insert("nature".to_string(), Value::Nature(Nature::Finite(nat)));
    members.insert("values".to_string(), Value::Seq(Rc::from(vals)));
    Ok(Completion::Value(Value::StructValue(Rc::new(
        StructValue { def, members },
    ))))
}

pub fn exec_builtin_set_belongs(
    eval: &mut Evaluator,
    rec: &Record,
    span: Option<Span>,
) -> EvalResult {
    let self_val = rec.0.get("self").unwrap();
    let cand_val = rec.0.get("v").unwrap();
    let b = sets::belongs(eval, cand_val, self_val, span)?;
    Ok(Completion::Value(Value::Bool(b)))
}

pub fn exec_builtin_set_belongs_range(
    eval: &mut Evaluator,
    rec: &Record,
    span: Option<Span>,
) -> EvalResult {
    let self_val = rec.0.get("self").unwrap();
    let cands = rec.0.get("candidates").unwrap();
    let br = sets::belongs_range(eval, self_val, cands, eval.config.proof_budget, span)?;
    Ok(Completion::Value(br.to_value()))
}

pub fn exec_is_predicate(eval: &mut Evaluator, rec: &Record) -> EvalResult {
    let v = rec.0.values().next().unwrap();
    Ok(Completion::Value(Value::Bool(analysis::is_predicate(
        eval, v,
    ))))
}

pub fn exec_is_range_producer(eval: &mut Evaluator, rec: &Record) -> EvalResult {
    let v = rec.0.values().next().unwrap();
    Ok(Completion::Value(Value::Bool(analysis::is_range_producer(
        eval, v,
    ))))
}

pub fn exec_param_space(eval: &mut Evaluator, rec: &Record, span: Option<Span>) -> EvalResult {
    let self_val = rec.0.values().next().unwrap();
    if let Some(callable_trait) = eval.registry.callable_trait.clone() {
        let nat = self_val.nature();
        let Some(impl_sv) = eval.registry.get_implementation(&callable_trait, &nat) else {
            return Err(eval.trap_error(
                format!("value of nature {nat} does not implement `_Callable`"),
                span,
            ));
        };
        let ps_fn = impl_sv.members.get("param_space").ok_or_else(|| {
            eval.trap_error("`_Callable` implementation missing `param_space`", span)
        })?;
        let mut args = BTreeMap::new();
        args.insert("self".to_string(), self_val.clone());
        return call::invoke_value_direct(eval, ps_fn, Value::Record(Rc::new(Record(args))), span);
    }

    match self_val {
        Value::Computation(c) => {
            let ps = c.try_param_space().ok_or_else(|| {
                eval.trap_error(
                    "cannot query `param_space` of unresolved recursive computation",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Shape(ps)))
        }
        Value::Nature(n) => Ok(Completion::Value(Value::Shape(Rc::new(
            call::construction_args_shape(eval, n, span)?,
        )))),
        other => Err(eval.trap_error(
            format!(
                "value of nature {} has no callable parameter space",
                other.nature()
            ),
            span,
        )),
    }
}

pub fn exec_io_input(eval: &mut Evaluator, span: Option<Span>) -> EvalResult {
    let line = eval
        .io
        .borrow_mut()
        .input()
        .map_err(|e| eval.trap_error(e, span))?;
    Ok(Completion::Value(Value::String(ChirpString::from_str(
        &line,
    ))))
}

#[allow(dead_code)]
fn _unused_same_check(a: &Value, b: &Value) -> bool {
    same(a, b)
}
