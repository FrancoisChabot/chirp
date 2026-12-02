use std::fmt;

use crate::diag::Span;

/// Unique identifier for a parsed Chirp module or snippet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModuleId(pub u32);

/// Definition-site identity for sameness by origin and components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OriginId {
    /// Syntactic AST site `(module, node_index)`.
    Ast { module: ModuleId, node: u32 },
    /// Built-in / internal origin tag.
    Builtin(u32),
    /// Dynamically minted origin token (`_mint_origin()` or omitted `origin` in nominal factory).
    Minted(u64),
}

impl OriginId {
    pub const MAKE_TRAIT: OriginId = OriginId::Builtin(1);
    pub const MINT_FINITE_RESULT: OriginId = OriginId::Builtin(2);
    pub const INTRINSIC_SET_FACTORY: OriginId = OriginId::Builtin(3);
    pub const INTRINSIC_SET_INTERFACE: OriginId = OriginId::Builtin(4);
    pub const INTRINSIC_CALLABLE_FACTORY: OriginId = OriginId::Builtin(5);
    pub const INTRINSIC_CALLABLE_INTERFACE: OriginId = OriginId::Builtin(6);
    pub const INTRINSIC_CALLABLE_INVOKE_PRED: OriginId = OriginId::Builtin(7);
    pub const INTRINSIC_SET_TRAIT: OriginId = OriginId::Builtin(8);
    pub const INTRINSIC_CALLABLE_TRAIT: OriginId = OriginId::Builtin(9);
}

#[derive(Debug, Clone)]
pub struct Module {
    pub id: ModuleId,
    pub entries: Vec<Stmt>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub is_mut: bool,
    pub is_pub: bool,
    pub is_final: bool,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Debug, Clone)]
pub struct ImplStmt {
    pub trait_expr: Expr,
    pub target_expr: Expr,
    pub entries: Vec<FieldAssign>,
}

#[derive(Debug, Clone)]
pub struct DestructureItem {
    pub span: Span,
    pub src: String,
    pub local: String,
    pub is_mut: bool,
    pub constraint: Option<Expr>,
}

#[derive(Debug, Clone)]
pub enum PathSegment {
    Field(String),
    Index(Expr),
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Let {
        modifiers: Modifiers,
        name: String,
        constraint: Option<Expr>,
        init: Expr,
    },
    LetDestructure {
        modifiers: Modifiers,
        items: Vec<DestructureItem>,
        init: Expr,
    },
    Assign {
        target: String,
        path: Vec<PathSegment>,
        op: Option<BinaryOp>,
        value: Expr,
    },
    Expr(Expr),
    Block {
        label: Option<String>,
        entries: Vec<Stmt>,
    },
    While {
        label: Option<String>,
        cond: Expr,
        body: Box<Stmt>,
    },
    For {
        label: Option<String>,
        var: String,
        check_set: bool,
        source: Expr,
        body: Box<Stmt>,
    },
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        else_branch: Option<Box<Stmt>>,
    },
    Match {
        subject: Expr,
        arms: Vec<MatchStmtArm>,
    },
    Impl(Box<ImplStmt>),
}

#[derive(Debug, Clone)]
pub struct MatchStmtArm {
    pub span: Span,
    pub selector: Expr,
    pub body: Stmt,
}

#[derive(Debug, Clone)]
pub struct MatchExprArm {
    pub span: Span,
    pub selector: Expr,
    pub body: Expr,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
    Neg,
    Complement,
    DerefSet,
    Deref,
    CmpEq,
    CmpNe,
    CmpLt,
    CmpLe,
    CmpGt,
    CmpGe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    NotIn,
    Union,
    Diff,
    Intersect,
    RangeHalf,
    RangeClosed,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Debug, Clone)]
pub struct FieldAssign {
    pub span: Span,
    pub name: String,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub enum CallArgs {
    Empty,
    Named(Vec<FieldAssign>),
    Positional {
        unnamed: Vec<Expr>,
        named: Vec<FieldAssign>,
    },
    Spread {
        base: Box<Expr>,
        overrides: Vec<FieldAssign>,
    },
}

#[derive(Debug, Clone)]
pub struct PredicateClause {
    pub origin: OriginId,
    pub span: Span,
    pub expr: Box<Expr>,
    pub free_vars: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StructSlot {
    pub span: Span,
    pub is_pos: bool,
    pub name: String,
    pub constraint: Expr,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct ShapeField {
    pub span: Span,
    pub name: String,
    pub constraint: Expr,
}

#[derive(Debug, Clone)]
pub struct LambdaParam {
    pub span: Span,
    pub is_pos: bool,
    pub name: String,
    pub constraint: Option<Expr>,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct MutualEntry {
    pub span: Span,
    pub name: String,
    pub constraint: Option<Expr>,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct MutualDef {
    pub origin: OriginId,
    pub entries: Vec<MutualEntry>,
    pub free_vars: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TraitDef {
    pub trait_origin: OriginId,
    pub factory_origin: OriginId,
    pub struct_origin: OriginId,
    pub self_param: String,
    pub slots: Vec<StructSlot>,
    pub predicate: Option<PredicateClause>,
    pub free_vars: Vec<String>,
}

/// A result expression and its closure information after lexical resolution.
#[derive(Debug, Clone)]
pub struct ResultClause {
    pub origin: OriginId,
    pub expr: Expr,
    pub captures: Vec<String>,
    pub dependent: bool,
}

impl ResultClause {
    pub fn new(origin: OriginId, expr: Expr) -> Self {
        Self {
            origin,
            expr,
            captures: Vec::new(),
            dependent: false,
        }
    }
}

impl std::ops::Deref for ResultClause {
    type Target = Expr;

    fn deref(&self) -> &Expr {
        &self.expr
    }
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Ident(String),
    LabelSet(String),
    IntLit(String),
    CharLit(char),
    StringLit(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Member {
        object: Box<Expr>,
        field: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: CallArgs,
    },
    Pipe {
        lhs: Box<Expr>,
        callee: Box<Expr>,
        unnamed: Vec<Expr>,
        named: Vec<FieldAssign>,
        is_call_form: bool,
    },
    EnumeratedSet(Vec<Expr>),
    RecordLit(Vec<FieldAssign>),
    RecordUpdate {
        base: Box<Expr>,
        overrides: Vec<FieldAssign>,
    },
    TupleLit(Vec<Expr>),
    PredicateSet {
        var: String,
        domain: Option<Box<Expr>>,
        predicate: PredicateClause,
    },
    StructDef {
        origin: OriginId,
        slots: Vec<StructSlot>,
        predicate: Option<PredicateClause>,
    },
    TraitDef(Box<TraitDef>),
    EnumDef {
        origin: OriginId,
        symbols: Vec<String>,
    },
    ShapeExpr {
        fields: Vec<ShapeField>,
        predicate: Option<PredicateClause>,
    },
    TupleShapeExpr(Vec<Expr>),
    Lambda {
        origin: OriginId,
        params: Vec<LambdaParam>,
        param_predicate: Option<PredicateClause>,
        result_constraint: Option<Box<ResultClause>>,
        body: Box<Stmt>,
        free_vars: Vec<String>,
    },
    ParamSpace {
        params: Vec<LambdaParam>,
        param_predicate: Option<PredicateClause>,
        grouped: bool,
    },
    SignatureArrow {
        lhs: Box<Expr>,
        rhs: Box<ResultClause>,
    },
    ProcedureSignature {
        params: Box<Expr>,
    },
    Mutual(Box<MutualDef>),
    DoBlock {
        label: Option<String>,
        constraint: Option<Box<Expr>>,
        entries: Vec<Stmt>,
        tail: Option<Box<Expr>>,
    },
    Return {
        value: Option<Box<Expr>>,
    },
    Break {
        label: Option<String>,
        value: Option<Box<Expr>>,
    },
    Continue {
        label: Option<String>,
    },
    IfExpr {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    MatchExpr {
        subject: Box<Expr>,
        arms: Vec<MatchExprArm>,
    },
}

/// Formats a readable indented AST dump for `--ast-dump`.
pub fn dump_ast(module: &Module) -> String {
    let mut out = String::new();
    out.push_str(&format!("Module(id={})\n", module.id.0));
    for stmt in &module.entries {
        dump_stmt(stmt, 1, &mut out);
    }
    out
}

fn indent(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn dump_stmt(stmt: &Stmt, depth: usize, out: &mut String) {
    indent(depth, out);
    match &stmt.kind {
        StmtKind::Let {
            modifiers,
            name,
            constraint,
            init,
        } => {
            out.push_str(&format!(
                "Let(pub={}, mut={}, final={}, name={})\n",
                modifiers.is_pub, modifiers.is_mut, modifiers.is_final, name
            ));
            if let Some(c) = constraint {
                indent(depth + 1, out);
                out.push_str("constraint:\n");
                dump_expr(c, depth + 2, out);
            }
            indent(depth + 1, out);
            out.push_str("init:\n");
            dump_expr(init, depth + 2, out);
        }

        StmtKind::LetDestructure {
            modifiers,
            items,
            init,
        } => {
            out.push_str(&format!(
                "LetDestructure(pub={}, final={})\n",
                modifiers.is_pub, modifiers.is_final
            ));
            for item in items {
                indent(depth + 1, out);
                out.push_str(&format!(
                    "item {} = mut={} {}\n",
                    item.src, item.is_mut, item.local
                ));
                if let Some(c) = &item.constraint {
                    indent(depth + 2, out);
                    out.push_str("constraint:\n");
                    dump_expr(c, depth + 3, out);
                }
            }
            indent(depth + 1, out);
            out.push_str("init:\n");
            dump_expr(init, depth + 2, out);
        }

        StmtKind::Assign {
            target,
            path,
            op,
            value,
        } => {
            let mut full = target.clone();
            for seg in path {
                match seg {
                    PathSegment::Field(f) => {
                        full.push('.');
                        full.push_str(f);
                    }
                    PathSegment::Index(_) => full.push_str("[...]"),
                }
            }
            if let Some(bin) = op {
                out.push_str(&format!("CompoundAssign({full}, {bin:?})\n"));
            } else {
                out.push_str(&format!("Assign({full})\n"));
            }
            for seg in path {
                if let PathSegment::Index(idx) = seg {
                    dump_expr(idx, depth + 1, out);
                }
            }
            dump_expr(value, depth + 1, out);
        }

        StmtKind::Expr(e) => {
            out.push_str("ExprStmt\n");
            dump_expr(e, depth + 1, out);
        }
        StmtKind::Block { label, entries } => {
            if let Some(lbl) = label {
                out.push_str(&format!("BlockStmt(#{lbl})\n"));
            } else {
                out.push_str("BlockStmt\n");
            }
            for s in entries {
                dump_stmt(s, depth + 1, out);
            }
        }

        StmtKind::While { label, cond, body } => {
            if let Some(lbl) = label {
                out.push_str(&format!("While(#{lbl})\n"));
            } else {
                out.push_str("While\n");
            }
            indent(depth + 1, out);
            out.push_str("cond:\n");
            dump_expr(cond, depth + 2, out);
            indent(depth + 1, out);
            out.push_str("body:\n");
            dump_stmt(body, depth + 2, out);
        }

        StmtKind::For {
            label,
            var,
            check_set,
            source,
            body,
        } => {
            if !check_set {
                out.push_str(&format!("For collection(label={label:?}, var={var})\n"));
            } else if let Some(lbl) = label {
                out.push_str(&format!("For(#{lbl}, var={var})\n"));
            } else {
                out.push_str(&format!("For(var={var})\n"));
            }
            indent(depth + 1, out);
            out.push_str("source:\n");
            dump_expr(source, depth + 2, out);
            indent(depth + 1, out);
            out.push_str("body:\n");
            dump_stmt(body, depth + 2, out);
        }

        StmtKind::Impl(imp) => {
            out.push_str("Impl\n");
            indent(depth + 1, out);
            out.push_str("trait:\n");
            dump_expr(&imp.trait_expr, depth + 2, out);
            indent(depth + 1, out);
            out.push_str("for:\n");
            dump_expr(&imp.target_expr, depth + 2, out);
            for e in &imp.entries {
                indent(depth + 1, out);
                out.push_str(&format!("{}:\n", e.name));
                dump_expr(&e.value, depth + 2, out);
            }
        }

        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            out.push_str("IfStmt\n");
            indent(depth + 1, out);
            out.push_str("cond:\n");
            dump_expr(cond, depth + 2, out);
            indent(depth + 1, out);
            out.push_str("then:\n");
            dump_stmt(then_branch, depth + 2, out);
            if let Some(el) = else_branch {
                indent(depth + 1, out);
                out.push_str("else:\n");
                dump_stmt(el, depth + 2, out);
            }
        }

        StmtKind::Match { subject, arms } => {
            out.push_str("MatchStmt\n");
            dump_expr(subject, depth + 1, out);
            for arm in arms {
                indent(depth + 1, out);
                out.push_str("Arm\n");
                indent(depth + 2, out);
                out.push_str("Selector:\n");
                dump_expr(&arm.selector, depth + 3, out);
                dump_stmt(&arm.body, depth + 2, out);
            }
        }
    }
}

fn dump_expr(expr: &Expr, depth: usize, out: &mut String) {
    indent(depth, out);
    match &expr.kind {
        ExprKind::Ident(s) => out.push_str(&format!("Ident({s})\n")),
        ExprKind::LabelSet(s) => out.push_str(&format!("LabelSet(.{s})\n")),
        ExprKind::IntLit(s) => out.push_str(&format!("Int({s})\n")),
        ExprKind::CharLit(c) => out.push_str(&format!("Char({c:?})\n")),
        ExprKind::StringLit(s) => out.push_str(&format!("String({s:?})\n")),
        ExprKind::Unary { op, expr } => {
            out.push_str(&format!("Unary({op:?})\n"));
            dump_expr(expr, depth + 1, out);
        }
        ExprKind::Binary { op, left, right } => {
            out.push_str(&format!("Binary({op:?})\n"));
            dump_expr(left, depth + 1, out);
            dump_expr(right, depth + 1, out);
        }

        ExprKind::Member { object, field } => {
            out.push_str(&format!("Member(.{field})\n"));
            dump_expr(object, depth + 1, out);
        }
        ExprKind::Index { object, index } => {
            out.push_str("Index\n");
            dump_expr(object, depth + 1, out);
            dump_expr(index, depth + 1, out);
        }

        ExprKind::Call { callee, args } => {
            out.push_str("Call\n");
            dump_expr(callee, depth + 1, out);
            match args {
                CallArgs::Empty => {
                    indent(depth + 1, out);
                    out.push_str("args: ()\n");
                }
                CallArgs::Named(fields) => {
                    for f in fields {
                        indent(depth + 1, out);
                        out.push_str(&format!("{} =\n", f.name));
                        dump_expr(&f.value, depth + 2, out);
                    }
                }

                CallArgs::Positional { unnamed, named } => {
                    for arg in unnamed {
                        indent(depth + 1, out);
                        out.push_str("pos_arg:\n");
                        dump_expr(arg, depth + 2, out);
                    }
                    for f in named {
                        indent(depth + 1, out);
                        out.push_str(&format!("{} =\n", f.name));
                        dump_expr(&f.value, depth + 2, out);
                    }
                }

                CallArgs::Spread { base, overrides } => {
                    indent(depth + 1, out);
                    out.push_str("spread:\n");
                    dump_expr(base, depth + 2, out);
                    for f in overrides {
                        indent(depth + 1, out);
                        out.push_str(&format!("{} =\n", f.name));
                        dump_expr(&f.value, depth + 2, out);
                    }
                }
            }
        }

        ExprKind::Pipe {
            lhs,
            callee,
            unnamed,
            named,
            is_call_form,
        } => {
            out.push_str(if *is_call_form {
                "Pipe(call)\n"
            } else {
                "Pipe(bare)\n"
            });
            dump_expr(lhs, depth + 1, out);
            dump_expr(callee, depth + 1, out);
            for arg in unnamed {
                indent(depth + 1, out);
                out.push_str("pos_arg:\n");
                dump_expr(arg, depth + 2, out);
            }
            for f in named {
                indent(depth + 1, out);
                out.push_str(&format!("{} =\n", f.name));
                dump_expr(&f.value, depth + 2, out);
            }
        }

        ExprKind::EnumeratedSet(items) => {
            out.push_str("EnumeratedSet\n");
            for item in items {
                dump_expr(item, depth + 1, out);
            }
        }

        ExprKind::RecordLit(fields) => {
            out.push_str("RecordLit\n");
            for f in fields {
                indent(depth + 1, out);
                out.push_str(&format!("{} =\n", f.name));
                dump_expr(&f.value, depth + 2, out);
            }
        }

        ExprKind::RecordUpdate { base, overrides } => {
            out.push_str("RecordUpdate\n");
            indent(depth + 1, out);
            out.push_str("base:\n");
            dump_expr(base, depth + 2, out);
            for f in overrides {
                indent(depth + 1, out);
                out.push_str(&format!("{} =\n", f.name));
                dump_expr(&f.value, depth + 2, out);
            }
        }

        ExprKind::PredicateSet {
            var,
            domain,
            predicate,
        } => {
            out.push_str(&format!(
                "PredicateSet(var={var}, free={:?})\n",
                predicate.free_vars
            ));
            if let Some(d) = domain {
                indent(depth + 1, out);
                out.push_str("domain:\n");
                dump_expr(d, depth + 2, out);
            }
            indent(depth + 1, out);
            out.push_str("predicate:\n");
            dump_expr(&predicate.expr, depth + 2, out);
        }

        ExprKind::StructDef {
            origin,
            slots,
            predicate,
        } => {
            out.push_str(&format!("StructDef(origin={origin:?})\n"));
            for s in slots {
                indent(depth + 1, out);
                out.push_str(&format!("slot {}:\n", s.name));
                dump_expr(&s.constraint, depth + 2, out);
                if let Some(d) = &s.default {
                    indent(depth + 2, out);
                    out.push_str("default:\n");
                    dump_expr(d, depth + 3, out);
                }
            }
            if let Some(p) = predicate {
                indent(depth + 1, out);
                out.push_str(&format!("predicate(free={:?}):\n", p.free_vars));
                dump_expr(&p.expr, depth + 2, out);
            }
        }

        ExprKind::TraitDef(td) => {
            let TraitDef {
                trait_origin,
                factory_origin,
                struct_origin,
                self_param,
                slots,
                predicate,
                free_vars,
            } = td.as_ref();
            out.push_str(&format!(
                "TraitDef(trait={trait_origin:?}, factory={factory_origin:?}, struct={struct_origin:?}, self={self_param}, free={free_vars:?})\n"
            ));
            for s in slots {
                indent(depth + 1, out);
                out.push_str(&format!("slot {}:\n", s.name));
                dump_expr(&s.constraint, depth + 2, out);
                if let Some(d) = &s.default {
                    indent(depth + 2, out);
                    out.push_str("default:\n");
                    dump_expr(d, depth + 3, out);
                }
            }
            if let Some(p) = predicate {
                indent(depth + 1, out);
                out.push_str(&format!("predicate(free={:?}):\n", p.free_vars));
                dump_expr(&p.expr, depth + 2, out);
            }
        }

        ExprKind::EnumDef { origin, symbols } => {
            out.push_str(&format!(
                "EnumDef(origin={origin:?}, symbols={symbols:?})\n"
            ));
        }

        ExprKind::ShapeExpr { fields, predicate } => {
            out.push_str("Shape\n");
            for f in fields {
                indent(depth + 1, out);
                out.push_str(&format!("field {}:\n", f.name));
                dump_expr(&f.constraint, depth + 2, out);
            }
            if let Some(p) = predicate {
                indent(depth + 1, out);
                out.push_str(&format!("predicate(free={:?}):\n", p.free_vars));
                dump_expr(&p.expr, depth + 2, out);
            }
        }

        ExprKind::TupleLit(items) => {
            out.push_str("TupleLit\n");
            for item in items {
                dump_expr(item, depth + 1, out);
            }
        }

        ExprKind::TupleShapeExpr(items) => {
            out.push_str("TupleShape\n");
            for item in items {
                dump_expr(item, depth + 1, out);
            }
        }

        ExprKind::Lambda {
            origin,
            params,
            param_predicate,
            result_constraint,
            body,
            free_vars,
        } => {
            out.push_str(&format!("Lambda(origin={origin:?}, free={free_vars:?})\n"));
            for p in params {
                indent(depth + 1, out);
                out.push_str(&format!("param {}\n", p.name));
                if let Some(c) = &p.constraint {
                    dump_expr(c, depth + 2, out);
                }
                if let Some(d) = &p.default {
                    indent(depth + 2, out);
                    out.push_str("default:\n");
                    dump_expr(d, depth + 3, out);
                }
            }
            if let Some(p) = param_predicate {
                indent(depth + 1, out);
                out.push_str(&format!("param_predicate(free={:?}):\n", p.free_vars));
                dump_expr(&p.expr, depth + 2, out);
            }
            if let Some(r) = result_constraint {
                indent(depth + 1, out);
                out.push_str("result_constraint:\n");
                dump_expr(r, depth + 2, out);
            }
            indent(depth + 1, out);
            out.push_str("body:\n");
            dump_stmt(body, depth + 2, out);
        }

        ExprKind::ParamSpace {
            params,
            param_predicate,
            grouped,
        } => {
            out.push_str(&format!("ParamSpace(grouped={grouped})\n"));
            for p in params {
                indent(depth + 1, out);
                out.push_str(&format!(
                    "param {}{}\n",
                    if p.is_pos { "pos " } else { "" },
                    p.name
                ));
                if let Some(c) = &p.constraint {
                    dump_expr(c, depth + 2, out);
                }
                if let Some(d) = &p.default {
                    indent(depth + 2, out);
                    out.push_str("default:\n");
                    dump_expr(d, depth + 3, out);
                }
            }
            if let Some(p) = param_predicate {
                indent(depth + 1, out);
                out.push_str(&format!("param_predicate(free={:?}):\n", p.free_vars));
                dump_expr(&p.expr, depth + 2, out);
            }
        }

        ExprKind::SignatureArrow { lhs, rhs } => {
            out.push_str("SignatureArrow\n");
            indent(depth + 1, out);
            out.push_str("lhs:\n");
            dump_expr(lhs, depth + 2, out);
            indent(depth + 1, out);
            out.push_str("rhs:\n");
            dump_expr(rhs, depth + 2, out);
        }

        ExprKind::ProcedureSignature { params } => {
            out.push_str("ProcedureSignature\n");
            dump_expr(params, depth + 1, out);
        }

        ExprKind::Mutual(m) => {
            let MutualDef {
                origin,
                entries,
                free_vars,
            } = m.as_ref();
            out.push_str(&format!("Mutual(origin={origin:?}, free={free_vars:?})\n"));
            for entry in entries {
                indent(depth + 1, out);
                out.push_str(&format!("entry {}:\n", entry.name));
                if let Some(c) = &entry.constraint {
                    indent(depth + 2, out);
                    out.push_str("constraint:\n");
                    dump_expr(c, depth + 3, out);
                }
                indent(depth + 2, out);
                out.push_str("value:\n");
                dump_expr(&entry.value, depth + 3, out);
            }
        }

        ExprKind::DoBlock {
            label,
            constraint,
            entries,
            tail,
        } => {
            out.push_str("DoBlock");
            if let Some(lbl) = label {
                out.push_str(&format!("(#{lbl})"));
            }
            out.push('\n');
            if let Some(c) = constraint {
                indent(depth + 1, out);
                out.push_str("constraint:\n");
                dump_expr(c, depth + 2, out);
            }
            for s in entries {
                dump_stmt(s, depth + 1, out);
            }
            if let Some(t) = tail {
                indent(depth + 1, out);
                out.push_str("tail:\n");
                dump_expr(t, depth + 2, out);
            }
        }

        ExprKind::Return { value } => {
            out.push_str("Return\n");
            if let Some(v) = value {
                dump_expr(v, depth + 1, out);
            }
        }

        ExprKind::Break { label, value } => {
            if let Some(lbl) = label {
                out.push_str(&format!("Break(#{lbl})\n"));
            } else {
                out.push_str("Break\n");
            }
            if let Some(v) = value {
                dump_expr(v, depth + 1, out);
            }
        }

        ExprKind::Continue { label } => {
            if let Some(lbl) = label {
                out.push_str(&format!("Continue(#{lbl})\n"));
            } else {
                out.push_str("Continue\n");
            }
        }

        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            out.push_str("IfExpr\n");
            dump_expr(cond, depth + 1, out);
            dump_expr(then_expr, depth + 1, out);
            dump_expr(else_expr, depth + 1, out);
        }

        ExprKind::MatchExpr { subject, arms } => {
            out.push_str("MatchExpr\n");
            dump_expr(subject, depth + 1, out);
            for arm in arms {
                indent(depth + 1, out);
                out.push_str("Arm\n");
                indent(depth + 2, out);
                out.push_str("Selector:\n");
                dump_expr(&arm.selector, depth + 3, out);
                dump_expr(&arm.body, depth + 2, out);
            }
        }
    }
}

impl fmt::Display for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OriginId::Ast { module, node } => write!(f, "m{}:n{node}", module.0),
            OriginId::Builtin(id) => write!(f, "builtin#{id}"),
            OriginId::Minted(id) => write!(f, "origin#{id}"),
        }
    }
}
