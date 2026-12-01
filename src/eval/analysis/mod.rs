mod control_flow;
mod enumeration;
mod ops_range;
mod purity;
mod ranges;
mod refinement;
mod results;
mod signatures;
mod termination;
mod value_producer;

pub(super) use enumeration::normal_belonging_over;
pub(super) use results::validate_recursive_dependent_result;
use results::{
    check_dependent_signature, dependent_result_bound, parameter_belonging,
    prove_parameter_predicate,
};

pub use control_flow::validate_module_control_flow;
use ops_range::{
    belonging_expr_range, binary_arith_expr_range, deref_expr_range, index_expr_range,
    int_binary_arith_range, int_neg_range, unary_neg_expr_range,
};
pub use purity::{is_comp_pure, is_pure};
pub use ranges::lambda_result_space;
pub(crate) use ranges::{
    callable_value_result_space, constraint_depends_on_open_trait, stmt_always_diverges,
    union_ranges,
};
use ranges::{eval_static_const, expr_range, extract_field_constraint_from_set};
pub(crate) use refinement::intersect_constraints;
use refinement::{bounds_to_int_set, extract_int_bounds, refine_condition, refine_var, IntBounds};
pub use signatures::check_signature_belongs;
pub use termination::is_terminating;
use value_producer::extract_constraint_result_bound;
pub use value_producer::{
    classify_value_producer, is_predicate, is_range_producer, is_value_producer,
};

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::diag::{Span, Trap};
use crate::eval::{call, sets, Evaluator, Signal};
use crate::model::set::DerefSet;
use crate::model::{
    same, same_nature, ChirpInt, ComposedSet, Computation, DependentResult, EnumeratedSet,
    LabelSet, NativeId, Nature, RangeKind, RangeSet, Record, ResultConstraint, Shape, Signature,
    TupleShape, Value,
};
use crate::syntax::ast::{self, BinaryOp, CallArgs, Expr, ExprKind, Stmt, StmtKind, UnaryOp};
