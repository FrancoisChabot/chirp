pub mod check;
pub mod display;
pub mod lower;
pub mod query;
pub mod refine;
pub mod signatures;
pub mod specialize;
pub mod types;
pub mod vm;
pub mod warnings;

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::syntax::OriginId;
pub use check::{
    compile_snapshot, refine_open, verify_reachable_instances, StaticCheckReport, StaticViolation,
    StaticViolationKind,
};
pub use display::{dump_instance, dump_template};
pub use lower::{LowerError, Lowerer};
pub use refine::refine_instance;
pub use specialize::get_or_specialize;
pub use types::{
    BasicBlock, BlockId, BlockParam, GuardOp, Inst, Instance, InstanceId, InstanceSummary,
    IrParamSpec, IrPredicate, IrResultClause, IrStructSlot, Op, RefineStats, RegistryMode,
    SpecializationKey, Template, TemplateId, Terminator, ValId,
};
pub use vm::{IrVm, VmStats};

type StagedOriginTemplateEntry = (
    OriginId,
    BTreeMap<String, crate::model::Value>,
    Option<crate::model::ResultConstraint>,
    TemplateId,
);

/// Central arena owning canonically lowered [`Template`]s and refinable [`Instance`]s.
///
/// Templates are lowered once per lexical lambda or module body; multiple [`Instance`]s
/// may be materialized from the same [`TemplateId`] under distinct [`SpecializationKey`]s.
#[derive(Debug)]
pub struct IrStore {
    pub templates: Vec<Template>,
    pub instances: Vec<Rc<Instance>>,
    /// Maps lexical `OriginId` of a lowered lambda to its `TemplateId`.
    pub origin_to_template: HashMap<OriginId, TemplateId>,
    /// Staged `UserLambda` templates keyed by `(OriginId, param_constraints, Option<ResultConstraint>)`.
    staged_origin_templates: Vec<StagedOriginTemplateEntry>,
    /// Per-template list of materialized `InstanceId`s for specialization lookup & reconciliation.
    pub template_instances: HashMap<TemplateId, Vec<InstanceId>>,
    /// Heuristic maximum distinct materializations per template before widening.
    pub max_instances_per_template: usize,
    /// Active `(TemplateId, InstanceId)` stack to detect recursive specialization cycles.
    pub active_specializations: Vec<(TemplateId, InstanceId)>,
}

impl Default for IrStore {
    fn default() -> Self {
        Self::new()
    }
}

impl IrStore {
    pub fn new() -> Self {
        Self {
            templates: Vec::new(),
            instances: Vec::new(),
            origin_to_template: HashMap::new(),
            staged_origin_templates: Vec::new(),
            template_instances: HashMap::new(),
            max_instances_per_template: 4,
            active_specializations: Vec::new(),
        }
    }

    pub fn add_template(&mut self, mut template: Template) -> TemplateId {
        let id = TemplateId(self.templates.len() as u32);
        template.id = id;
        if let Some(origin) = template.origin {
            self.origin_to_template.insert(origin, id);
        }
        self.templates.push(template);
        id
    }

    pub fn add_template_uncached(&mut self, mut template: Template) -> TemplateId {
        let id = TemplateId(self.templates.len() as u32);
        template.id = id;
        self.templates.push(template);
        id
    }

    pub fn staged_template_for_origin(
        &self,
        origin: OriginId,
        param_constraints: &BTreeMap<String, crate::model::Value>,
        result_constraint: Option<&crate::model::ResultConstraint>,
    ) -> Option<TemplateId> {
        self.staged_origin_templates
            .iter()
            .find(|(o, pc, rc, _)| {
                *o == origin
                    && pc.len() == param_constraints.len()
                    && pc.iter().all(|(k, v)| {
                        param_constraints
                            .get(k)
                            .is_some_and(|pv| crate::model::same(v, pv))
                    })
                    && match (rc.as_ref(), result_constraint) {
                        (None, None) => true,
                        (
                            Some(crate::model::ResultConstraint::Fixed(a)),
                            Some(crate::model::ResultConstraint::Fixed(b)),
                        ) => crate::model::same(a, b),
                        (
                            Some(crate::model::ResultConstraint::Dependent(a)),
                            Some(crate::model::ResultConstraint::Dependent(b)),
                        ) => crate::model::same(
                            &crate::model::Value::Computation(a.computation.clone()),
                            &crate::model::Value::Computation(b.computation.clone()),
                        ),
                        _ => false,
                    }
            })
            .map(|(_, _, _, tid)| *tid)
    }

    pub fn register_staged_template(
        &mut self,
        origin: OriginId,
        param_constraints: BTreeMap<String, crate::model::Value>,
        result_constraint: Option<crate::model::ResultConstraint>,
        tid: TemplateId,
    ) {
        self.staged_origin_templates
            .push((origin, param_constraints, result_constraint, tid));
    }

    pub fn staged_template_by_origin(&self, origin: OriginId) -> Option<TemplateId> {
        self.staged_origin_templates
            .iter()
            .find(|(o, _, _, _)| *o == origin)
            .map(|(_, _, _, tid)| *tid)
    }

    pub fn template(&self, id: TemplateId) -> &Template {
        &self.templates[id.0 as usize]
    }

    pub fn template_for_origin(&self, origin: OriginId) -> Option<TemplateId> {
        self.origin_to_template.get(&origin).copied()
    }

    /// Returns an existing unspecialized `Open`-mode instance of `tid`, if one has been materialized.
    pub fn default_open_instance(&self, tid: TemplateId) -> Option<InstanceId> {
        self.instances_of(tid).iter().copied().find(|&iid| {
            let key = &self.instance(iid).key;
            !key.registry_mode.is_frozen()
                && key
                    .capture_constraints
                    .iter()
                    .all(|c| matches!(c, crate::model::Value::UniversalSet))
                && key
                    .arg_constraints
                    .iter()
                    .all(|c| matches!(c, crate::model::Value::UniversalSet))
        })
    }

    pub fn materialize(&mut self, key: SpecializationKey) -> InstanceId {
        let tid = key.template;
        let id = InstanceId(self.instances.len() as u32);
        let template = &self.templates[tid.0 as usize];
        let instance = Rc::new(Instance::from_template(id, template, key));
        self.instances.push(instance);
        self.template_instances.entry(tid).or_default().push(id);
        id
    }

    pub fn instance(&self, id: InstanceId) -> &Instance {
        &self.instances[id.0 as usize]
    }

    pub fn instance_rc(&self, id: InstanceId) -> Rc<Instance> {
        self.instances[id.0 as usize].clone()
    }

    pub fn instance_mut(&mut self, id: InstanceId) -> &mut Instance {
        Rc::make_mut(&mut self.instances[id.0 as usize])
    }

    pub fn instances_of(&self, tid: TemplateId) -> &[InstanceId] {
        self.template_instances
            .get(&tid)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}
