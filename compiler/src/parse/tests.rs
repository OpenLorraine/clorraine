//! In-module tests for the parser.

use super::*;
use crate::ast::*;
use crate::diag::Diagnostics;

/// Parses a source string and returns the program with the diagnostic codes.
fn parse(source: &str) -> (Program, Vec<String>) {
    let mut sources = SourceMap::new();
    let id = sources.add_file("test.clo".to_owned(), source.to_owned());
    let mut diagnostics = Diagnostics::new(false, None);
    let program = Parser::new(&sources, id, &mut diagnostics).parse_program();
    let codes = diagnostics
        .items()
        .iter()
        .map(|diagnostic| diagnostic.code.to_owned())
        .collect();
    (program, codes)
}

/// First function item of a program.
fn first_func(program: &Program) -> &FuncDecl {
    program
        .items
        .iter()
        .find_map(|item| match item {
            Item::Func(func) => Some(func),
            _ => None,
        })
        .expect("expected a function item")
}

/// Initializer of the named `let` binding.
fn let_value<'a>(func: &'a FuncDecl, name: &str) -> &'a Expr {
    for statement in &func.body.statements {
        if let Stmt::Let(binding) = statement {
            if binding.name == name {
                return binding.value.as_ref().expect("let initializer");
            }
        }
    }
    panic!("no let binding named {name}");
}

#[test]
fn a_representative_program_parses_cleanly() {
    let source = r#"
module Demo.App;

import { println as out } from std.io;

struct Point { x: i32; y: i32; }

enum Mode : u8 { A, B = 5 }

handle File freedBy CloseFile;

func add(a: i32, b: i32): i32 { return a + b; }

func main(): i32 {
    let p = Point { x: 1, y: 2 };
    let values = [1, 2, 3];
    let total = 0;
    for (value in values) { total = total + value; }
    for (let i = 0; i < 3; i = i + 1) { total = total + i; }
    while (total > 0) { total = total - 1; }
    do { total = total + 1; } while (total < 1);
    if (total == 0) { total = 1; } else if (total == 1) { total = 2; } else { total = 3; }
    switch (total) { case 1: break; default: total = 0; }
    let f = (x: i32) => x + 1;
    let t = $"v={total}";
    defer { total = 0; }
    unsafe { let q = p; }
    return add(total, 1) + f(2);
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    assert_eq!(program.module.name.to_dotted(), "Demo.App");
    assert_eq!(program.imports.len(), 1);
    assert_eq!(program.imports[0].items[0].alias.as_deref(), Some("out"));
    assert_eq!(program.items.len(), 5);
}

#[test]
fn generic_calls_and_comparisons_disambiguate() {
    let source = r#"
func shapes(a: i32, b: i32, c: i32, f: i32): i32 {
    let call = f<i32>(1);
    let chained = a < b > (c);
    let relation = a < b;
    let grouped = (a < b) > (c);
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let ExprKind::Call { type_args, .. } = &let_value(func, "call").kind else {
        panic!("expected a generic call");
    };
    assert_eq!(type_args.len(), 1);
    let ExprKind::Call { type_args, .. } = &let_value(func, "chained").kind else {
        panic!("`a < b > (c)` must parse as a generic call");
    };
    assert_eq!(type_args.len(), 1);
    let ExprKind::Binary { op: BinaryOp::Lt, .. } = &let_value(func, "relation").kind else {
        panic!("expected a relational comparison");
    };
    let ExprKind::Binary { op: BinaryOp::Gt, left, .. } = &let_value(func, "grouped").kind else {
        panic!("expected the parenthesized comparison");
    };
    assert!(matches!(left.kind, ExprKind::Binary { op: BinaryOp::Lt, .. }));
}

#[test]
fn struct_literals_and_blocks_disambiguate() {
    let source = r#"
struct Point { x: i32; y: i32; }
func main(): i32 {
    Point { x: 1, y: 2 };
    { let y = 1; }
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let Stmt::Expr(expr) = &func.body.statements[0] else {
        panic!("expected the struct-literal expression statement");
    };
    let ExprKind::StructLiteral { name, fields, .. } = &expr.kind else {
        panic!("expected a struct literal");
    };
    assert_eq!(name.to_dotted(), "Point");
    assert_eq!(fields.len(), 2);
    let Stmt::Block(block) = &func.body.statements[1] else {
        panic!("expected a block statement");
    };
    assert_eq!(block.statements.len(), 1);
}

#[test]
fn both_for_forms_disambiguate() {
    let source = r#"
func main(): i32 {
    let values = [1, 2, 3];
    for (value in values) { }
    for (borrow value in values) { }
    for (let i = 0; i < 3; i = i + 1) { }
    for (;;) { }
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let Stmt::ForIn(element) = &func.body.statements[1] else {
        panic!("expected the element form");
    };
    assert!(!element.borrow);
    let Stmt::ForIn(borrowed) = &func.body.statements[2] else {
        panic!("expected the borrowing element form");
    };
    assert!(borrowed.borrow);
    let Stmt::ForC(counted) = &func.body.statements[3] else {
        panic!("expected the three-clause form");
    };
    assert!(matches!(counted.init, Some(ForInit::Let(_))));
    let Stmt::ForC(infinite) = &func.body.statements[4] else {
        panic!("expected the infinite form");
    };
    assert!(infinite.init.is_none());
    assert!(infinite.condition.is_none());
    assert!(infinite.step.is_empty());
}

#[test]
fn lambdas_groupings_and_array_literals_disambiguate() {
    let source = r#"
func main(): i32 {
    let f = (x: i32) => x + 1;
    let g = (1 + 2);
    let h = [1, 2];
    let k = [borrow x](y: i32) => { return y; };
    let m = [];
    let n = [1, 2; 0];
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let ExprKind::Lambda { captures, params, .. } = &let_value(func, "f").kind else {
        panic!("expected a lambda");
    };
    assert!(captures.is_empty());
    assert_eq!(params.len(), 1);
    assert!(matches!(let_value(func, "g").kind, ExprKind::Binary { .. }));
    let ExprKind::ArrayLiteral { elements, fill } = &let_value(func, "h").kind else {
        panic!("expected an array literal");
    };
    assert_eq!(elements.len(), 2);
    assert!(fill.is_none());
    let ExprKind::Lambda { captures, .. } = &let_value(func, "k").kind else {
        panic!("expected a capturing lambda");
    };
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].mode, Mode::Borrow);
    assert!(matches!(
        &let_value(func, "m").kind,
        ExprKind::ArrayLiteral { elements, .. } if elements.is_empty()
    ));
    let ExprKind::ArrayLiteral { elements, fill } = &let_value(func, "n").kind else {
        panic!("expected an array literal");
    };
    assert_eq!(elements.len(), 2);
    assert!(fill.is_some());
}

#[test]
fn unsafe_block_and_prefix_operator_differ() {
    let source = r#"
func main(): i32 {
    unsafe { }
    let p = unsafe q;
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    assert!(matches!(func.body.statements[0], Stmt::Unsafe(_)));
    assert!(matches!(let_value(func, "p").kind, ExprKind::Unsafe(_)));
}

#[test]
fn raw_binds_to_the_next_type_atom() {
    let source = "func f(mem: raw u8[4], p: raw u8?): void { }";
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let TypeKind::Array { element, extents } = &func.params[0].ty.kind else {
        panic!("expected an array of raw pointers");
    };
    assert!(matches!(element.kind, TypeKind::Raw(_)));
    assert_eq!(extents.len(), 1);
    assert!(matches!(func.params[1].ty.kind, TypeKind::Raw(_)));
    assert!(func.params[1].ty.nullable);
}

#[test]
fn function_types_and_extents_parse() {
    let source = "func apply(f: func(i32): bool, xs: u8[], ys: u8[4], zs: u8[][8]): void { }";
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let TypeKind::Function { params, .. } = &func.params[0].ty.kind else {
        panic!("expected a function pointer type");
    };
    assert_eq!(params.len(), 1);
    let TypeKind::Array { extents, .. } = &func.params[1].ty.kind else {
        panic!("expected a slice type");
    };
    assert!(extents[0].size.is_none());
    let TypeKind::Array { extents, .. } = &func.params[2].ty.kind else {
        panic!("expected a fixed array type");
    };
    assert!(extents[0].size.is_some());
    let TypeKind::Array { extents, .. } = &func.params[3].ty.kind else {
        panic!("expected a multi-extent array type");
    };
    assert_eq!(extents.len(), 2);
}

#[test]
fn diagnostic_only_starts_report_their_codes() {
    let source = r#"
module M;
union Value { a: i32; }
func demo(): void { volatile let x: u32 = 0; }
func fmt(): str { let x = 1; return $"{x:04x}"; }
"#;
    let (_, codes) = parse(source);
    assert_eq!(codes, ["E10204", "E10208", "E10501"]);
}

#[test]
fn keyword_and_reserved_declaration_names_report_their_codes() {
    let (_, keyword_codes) = parse("func main(): i32 { let if = 1; return 0; }");
    assert!(keyword_codes.contains(&"E20005".to_owned()));
    let reserved = parse("func sizeof(x: i32): i32 { return x; }");
    assert_eq!(reserved.1, ["E20006"]);
    let intrinsic = parse("intrinsic func readVolatile16(addr: raw u16): u16;");
    assert!(intrinsic.1.is_empty(), "intrinsic names may be reserved");
}

#[test]
fn a_stray_token_reports_once_and_parsing_continues() {
    let source = r#"
module M;
}
func main(): i32 { return 0; }
"#;
    let (program, codes) = parse(source);
    assert_eq!(codes, ["E20000"]);
    assert_eq!(program.items.len(), 1);
    assert_eq!(first_func(&program).name, "main");
}

#[test]
fn template_placeholders_are_parsed_expressions() {
    let source = r#"func main(): i32 { let x = 1; let t = $"v={x + 1}"; return 0; }"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let ExprKind::Template(pieces) = &let_value(func, "t").kind else {
        panic!("expected a template");
    };
    assert!(matches!(pieces[0], TemplatePiece::Literal(_)));
    let TemplatePiece::Placeholder(expr) = &pieces[1] else {
        panic!("expected a placeholder");
    };
    assert!(matches!(expr.kind, ExprKind::Binary { op: BinaryOp::Add, .. }));
}

#[test]
fn stray_closing_angles_are_reported_without_breaking_later_parsing() {
    let source = r#"
func main(): i32 {
    let stray: Box<i32>> = other;
    let made = make<i32>(1);
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert_eq!(codes, ["E20000"]);
    let func = first_func(&program);
    assert!(matches!(let_value(func, "made").kind, ExprKind::Call { .. }));
}

#[test]
fn top_level_volatile_before_a_non_item_reports_once() {
    let (_, codes) = parse("volatile 123");
    assert_eq!(codes, ["E10208", "E20000"]);
}

#[test]
fn module_volatile_let_is_valid_and_misplaced_volatile_recovers() {
    let valid = parse("volatile let shared: u32 = 0;");
    assert!(valid.1.is_empty(), "unexpected diagnostics: {:?}", valid.1);
    let misplaced = parse("volatile func helper(): void { }");
    assert_eq!(misplaced.1, ["E10208"]);
    assert_eq!(misplaced.0.items.len(), 1);
}

#[test]
fn comptime_functions_parse_fully() {
    let source = r#"
comptime func tableSize(n: i32): i32 { return n * 4; }
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    assert!(matches!(program.items[0], Item::Comptime(_)));
}

#[test]
fn nested_type_arguments_parse() {
    let source = r#"
func main(): i32 {
    let value: Box<Box<i32>> = other;
    let made = make<Box<i32>>(1);
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let Stmt::Let(binding) = &func.body.statements[0] else {
        panic!("expected a let binding");
    };
    let TypeKind::Named { args, .. } = &binding.ty.as_ref().expect("declared type").kind else {
        panic!("expected a named type");
    };
    assert_eq!(args.len(), 1);
    let ExprKind::Call { type_args, .. } = &let_value(func, "made").kind else {
        panic!("expected a generic call");
    };
    assert_eq!(type_args.len(), 1);
}

#[test]
fn a_declared_type_closed_by_ge_owes_the_declaration_its_eq() {
    let source = r#"
func main(): i32 {
    let a: G<i32>= G<i32> { v: 1 };
    let b: G<G<i32>>= [x][0];
    const c: G<i32>= x;
    let d = x >= y;
    z >>= 1;
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let Stmt::Let(b) = &func.body.statements[1] else {
        panic!("expected a let binding");
    };
    // The owed `=` ends the type: `[x]` is the initializer, not an extent.
    let TypeKind::Named { args, .. } = &b.ty.as_ref().expect("declared type").kind else {
        panic!("expected a named type");
    };
    assert_eq!(args.len(), 1);
    assert!(matches!(let_value(func, "b").kind, ExprKind::Index { .. }));
    assert!(matches!(let_value(func, "a").kind, ExprKind::StructLiteral { .. }));
    assert!(matches!(let_value(func, "d").kind, ExprKind::Binary { op: BinaryOp::Ge, .. }));
}

#[test]
fn an_owed_eq_ends_the_type_argument_list() {
    // One `>` too many, and a list that would go on after the owed `=`, are
    // syntax errors.
    for source in [
        "func main(): i32 { let a: G<i32>>= x; return 0; }",
        "func main(): i32 { let a: H<G<i32>=, i32> = x; return 0; }",
        "func main(): i32 { let a: G<i32>=? = x; return 0; }",
    ] {
        let (_, codes) = parse(source);
        assert!(codes.iter().any(|code| code == "E20000"), "{source}: {codes:?}");
    }
}

#[test]
fn a_stray_close_angle_is_relational() {
    let source = r#"
func compare(a: i32, b: i32, c: i32): i32 {
    let chained = a < b > c;
    let nested = a < b > (c);
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    let func = first_func(&program);
    let ExprKind::Binary { op: BinaryOp::Gt, left, .. } = &let_value(func, "chained").kind else {
        panic!("`a < b > c` must parse as a comparison chain");
    };
    assert!(matches!(left.kind, ExprKind::Binary { op: BinaryOp::Lt, .. }));
    let ExprKind::Call { .. } = &let_value(func, "nested").kind else {
        panic!("`a < b > (c)` must parse as a generic call");
    };
}

#[test]
fn lexical_errors_do_not_cascade() {
    assert_eq!(parse("func main(): i32 { let s: str = \"no close;\n return 0; }").1, ["E20002"]);
    assert_eq!(parse("func main(): i32 { let n = 0x; return 0; }").1, ["E20004"]);
    assert_eq!(parse("func main(): i32 { let c: u8 = 'ab'; return 0; }").1, ["E20007"]);
}

#[test]
fn imports_and_qualified_names_parse() {
    let source = r#"
module A.B;
import { readFile as load, File } from std.io;
func main(): i32 {
    let f = std.io.open("name");
    return 0;
}
"#;
    let (program, codes) = parse(source);
    assert!(codes.is_empty(), "unexpected diagnostics: {codes:?}");
    assert_eq!(program.imports[0].items.len(), 2);
    assert_eq!(program.imports[0].items[0].alias.as_deref(), Some("load"));
    let func = first_func(&program);
    let ExprKind::Call { callee, .. } = &let_value(func, "f").kind else {
        panic!("expected a call");
    };
    let ExprKind::Qualified(name) = &callee.kind else {
        panic!("expected a qualified name");
    };
    assert_eq!(name.to_dotted(), "std.io.open");
}

// ---------------------------------------------------------------------------
// Nesting bounds. Inputs at the limit run on a thread with the compiler's
// stack, never on the test harness's small thread.
// ---------------------------------------------------------------------------

/// Runs `f` on a thread with the compiler's stack.
fn on_compiler_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    crate::stack::spawn_with_stack(crate::stack::COMPILER_STACK_BYTES, f)
        .expect("start the compiler thread")
}

/// Parses `text` as a function body and returns the height the parser
/// tracked, the body, and the diagnostic codes.
fn parse_body_text(text: &str) -> (u32, Block, Vec<String>) {
    let mut sources = SourceMap::new();
    let id = sources.add_file("body.clo".to_owned(), text.to_owned());
    let mut diagnostics = Diagnostics::new(false, None);
    let (body, height) = Parser::new(&sources, id, &mut diagnostics).parse_body();
    let codes = diagnostics
        .items()
        .iter()
        .map(|diagnostic| diagnostic.code.to_owned())
        .collect();
    (height, body, codes)
}

/// Parses `text` as one expression one level below a body and returns the
/// parser for inspection along with the diagnostic codes.
fn with_expression_parser<R>(text: &str, inspect: impl FnOnce(&mut Parser<'_>) -> R) -> (R, Vec<String>) {
    let mut sources = SourceMap::new();
    let id = sources.add_file("expr.clo".to_owned(), text.to_owned());
    let mut diagnostics = Diagnostics::new(false, None);
    let result = {
        let mut parser = Parser::new(&sources, id, &mut diagnostics);
        parser.depth = 1;
        let _ = parser.child_expression();
        inspect(&mut parser)
    };
    let codes = diagnostics
        .items()
        .iter()
        .map(|diagnostic| diagnostic.code.to_owned())
        .collect();
    (result, codes)
}

/// The height of a block's contents by a recursive walk of the tree: the
/// greatest height of its statements, 0 when empty.
fn walk_block(block: &Block) -> u32 {
    block.statements.iter().map(walk_stmt).max().unwrap_or(0)
}

/// A statement's height by a recursive walk; the statement and its block
/// share one level.
fn walk_stmt(statement: &Stmt) -> u32 {
    let inner = match statement {
        Stmt::Let(binding) => walk_type_opt(binding.ty.as_ref()).max(walk_expr_opt(binding.value.as_ref())),
        Stmt::Const(binding) => walk_type_opt(binding.ty.as_ref()).max(walk_expr(&binding.value)),
        Stmt::Expr(expr) => walk_expr(expr),
        Stmt::If(branch) => walk_if_inner(branch),
        Stmt::While(stmt) => walk_expr(&stmt.condition).max(walk_block(&stmt.body)),
        Stmt::DoWhile(stmt) => walk_expr(&stmt.condition).max(walk_block(&stmt.body)),
        Stmt::ForC(stmt) => {
            let init = match &stmt.init {
                Some(ForInit::Let(binding)) => {
                    1 + walk_type_opt(binding.ty.as_ref()).max(walk_expr_opt(binding.value.as_ref()))
                }
                Some(ForInit::Const(binding)) => {
                    1 + walk_type_opt(binding.ty.as_ref()).max(walk_expr(&binding.value))
                }
                Some(ForInit::Expr(exprs)) => exprs.iter().map(walk_expr).max().unwrap_or(0),
                None => 0,
            };
            init.max(walk_expr_opt(stmt.condition.as_ref()))
                .max(stmt.step.iter().map(walk_expr).max().unwrap_or(0))
                .max(walk_block(&stmt.body))
        }
        Stmt::ForIn(stmt) => walk_expr(&stmt.iterable).max(walk_block(&stmt.body)),
        Stmt::Return { value, .. } => walk_expr_opt(value.as_ref()),
        Stmt::Break(_) | Stmt::Continue(_) => 0,
        Stmt::Switch(stmt) => {
            let mut height = walk_expr(&stmt.scrutinee);
            for clause in &stmt.clauses {
                if let SwitchLabel::Case(label) = &clause.label {
                    height = height.max(walk_expr(label));
                }
                for inner in &clause.statements {
                    height = height.max(walk_stmt(inner));
                }
            }
            height
        }
        Stmt::Defer(block) | Stmt::Unsafe(block) | Stmt::Block(block) => walk_block(block),
    };
    1 + inner
}

/// An `if` arm's children by a recursive walk; a nested `else if` arm is one
/// level below.
fn walk_if_inner(branch: &IfStmt) -> u32 {
    let else_height = match &branch.else_branch {
        Some(ElseBranch::Block(block)) => walk_block(block),
        Some(ElseBranch::If(next)) => 1 + walk_if_inner(next),
        None => 0,
    };
    walk_expr(&branch.condition)
        .max(walk_block(&branch.then_block))
        .max(else_height)
}

/// An optional expression's height, 0 when absent.
fn walk_expr_opt(expr: Option<&Expr>) -> u32 {
    expr.map_or(0, walk_expr)
}

/// An optional type's nesting height, 0 when absent.
fn walk_type_opt(ty: Option<&Type>) -> u32 {
    ty.map_or(0, walk_type)
}

/// An expression's height by a recursive walk. Parentheses leave no node, so
/// the inputs compared with it have none.
fn walk_expr(expr: &Expr) -> u32 {
    let children = match &expr.kind {
        ExprKind::Int(_, _)
        | ExprKind::Float(_)
        | ExprKind::Char(_)
        | ExprKind::Str(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::Name(_)
        | ExprKind::Qualified(_)
        | ExprKind::Error => 0,
        ExprKind::Call {
            callee,
            type_args,
            args,
        } => walk_expr(callee)
            .max(type_args.iter().map(walk_type).max().unwrap_or(0))
            .max(args.iter().map(|arg| walk_expr(&arg.value)).max().unwrap_or(0)),
        ExprKind::Index { base, index } => walk_expr(base).max(walk_expr(index)),
        ExprKind::Member { base, .. } => walk_expr(base),
        ExprKind::Unary { operand, .. } | ExprKind::Unsafe(operand) => walk_expr(operand),
        ExprKind::Binary { left, right, .. } => walk_expr(left).max(walk_expr(right)),
        ExprKind::Assign { target, value, .. } => walk_expr(target).max(walk_expr(value)),
        ExprKind::Conditional {
            condition,
            then_value,
            else_value,
        } => walk_expr(condition)
            .max(walk_expr(then_value))
            .max(walk_expr(else_value)),
        ExprKind::Cast { ty, value } | ExprKind::RawCast { ty, value } => {
            walk_type(ty).max(walk_expr(value))
        }
        ExprKind::StructLiteral {
            type_args, fields, ..
        } => type_args
            .iter()
            .map(walk_type)
            .max()
            .unwrap_or(0)
            .max(fields.iter().map(|field| walk_expr(&field.value)).max().unwrap_or(0)),
        ExprKind::ArrayLiteral { elements, fill } => elements
            .iter()
            .map(walk_expr)
            .max()
            .unwrap_or(0)
            .max(fill.as_deref().map_or(0, walk_expr)),
        ExprKind::Lambda { params, body, .. } => {
            let body = match body {
                LambdaBody::Expr(value) => walk_expr(value),
                LambdaBody::Block(block) => walk_block(block),
            };
            params.iter().map(|param| walk_type(&param.ty)).max().unwrap_or(0).max(body)
        }
        ExprKind::IntrinsicCall { args, .. } => args
            .iter()
            .map(|arg| match arg {
                IntrinsicArg::Expr(value) => walk_expr(value),
                IntrinsicArg::Type(ty) => walk_type(ty),
            })
            .max()
            .unwrap_or(0),
        ExprKind::Template(pieces) => pieces
            .iter()
            .map(|piece| match piece {
                TemplatePiece::Literal(_) => 0,
                TemplatePiece::Placeholder(value) => walk_expr(value),
            })
            .max()
            .unwrap_or(0),
    };
    1 + children
}

/// A type's nesting height by a recursive walk, extents included.
fn walk_type(ty: &Type) -> u32 {
    let children = match &ty.kind {
        TypeKind::Void
        | TypeKind::Scalar(_)
        | TypeKind::Str
        | TypeKind::CString
        | TypeKind::StaticStr
        | TypeKind::Error => 0,
        TypeKind::Raw(target) => walk_type(target),
        TypeKind::Named { args, .. } => args.iter().map(walk_type).max().unwrap_or(0),
        TypeKind::Array { element, extents } => walk_type(element).max(
            extents
                .iter()
                .map(|extent| extent.size.as_ref().map_or(0, walk_expr))
                .max()
                .unwrap_or(0),
        ),
        TypeKind::Function { params, returns } => params
            .iter()
            .map(|param| walk_type(&param.ty))
            .max()
            .unwrap_or(0)
            .max(walk_type(returns)),
    };
    1 + children
}

#[test]
fn should_track_the_height_a_recursive_walk_computes() {
    let bodies = [
        "{ }",
        "{ return 0; }",
        "{ let x: i32 = a + b * c - d; }",
        "{ let x = f(g(h(1)), 2)[3].v.w; x++; }",
        "{ { { { } } } let y: W<W<i32>>[n + 1] = W<W<i32>> { v: W<i32> { v: 1 } }; }",
        "{ if (a) { b = 1; } else if (c) { d = e = f; } else { g(); } }",
        "{ while (a < b) { for (let i: i32 = 0; i < n; i = i + 1) { x = c ? -i : !d; } } }",
        "{ for (borrow e in xs) { switch (e) { case 1: f(); default: break; } } }",
        "{ do { defer { g(); } unsafe { h(); } } while (k); }",
        "{ const c: i32 = 3; let l = (x: i32) => { return x + c; }; let m = [1, 2; 0]; }",
        "{ println($\"{a + b} and {f(c)}\"); let s = sizeof(W<raw u8>); let r = raw u8(p); }",
    ];
    for text in bodies {
        let (height, body, codes) = parse_body_text(text);
        assert!(codes.is_empty(), "{text}: {codes:?}");
        assert_eq!(height, 1 + walk_block(&body), "{text}");
    }
}

#[test]
fn should_bound_a_left_chain_by_its_height() {
    // The binary loop never descends for a chain, so only the height check
    // can stop it: inside a `let` in the body, 1,022 terms reach level
    // 1,024 and one more term passes it.
    let chain = |terms: usize| format!("{{ let x = {}; }}", vec!["1"; terms].join(" + "));
    let (height, body, codes) = on_compiler_stack(move || parse_body_text(&chain(1022)));
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(height, 1024);
    assert_eq!(height, 1 + walk_block(&body));
    let (_, _, codes) = on_compiler_stack(move || parse_body_text(&chain(1023)));
    assert_eq!(codes, vec!["E20009"]);
}

#[test]
fn should_bound_a_shallow_descent_over_a_deep_tree() {
    // Forty parenthesis levels of forty terms each descend about eighty
    // levels but build a tree about 1,600 high.
    let mut text = "1".to_owned();
    for _ in 0..40 {
        text = format!("({text}{})", " + 1".repeat(40));
    }
    let source = format!("{{ let x = {text}; }}");
    let (_, body, codes) = on_compiler_stack(move || parse_body_text(&source));
    assert_eq!(codes, vec!["E20009"]);
    assert!(body.statements.is_empty(), "the abandoned statement is not built");
}

#[test]
fn should_agree_on_the_limit_by_descent_and_by_height() {
    // Nested calls reach the limit by descent; the deepest accepted input has
    // a tracked height of exactly the limit.
    let calls = |depth: usize| format!("{{ let x = {}1{}; }}", "f(".repeat(depth), ")".repeat(depth));
    let (height, body, codes) = on_compiler_stack(move || parse_body_text(&calls(1021)));
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(height, MAX_NESTING);
    assert_eq!(height, 1 + walk_block(&body));
    let (_, _, codes) = on_compiler_stack(move || parse_body_text(&calls(1022)));
    assert_eq!(codes, vec!["E20009"]);
}

#[test]
fn should_not_repeat_a_speculative_attempt() {
    let mut text = "0".to_owned();
    for _ in 0..30 {
        text = format!("x < y[{text}]");
    }
    let (attempts, codes) = with_expression_parser(&text, |parser| parser.attempts.clone());
    assert!(codes.is_empty(), "{codes:?}");
    let unique: HashSet<_> = attempts.iter().copied().collect();
    assert_eq!(unique.len(), attempts.len(), "an attempt was repeated");
    assert!(attempts.len() <= 2 * 30, "{} attempts", attempts.len());
}

#[test]
fn should_record_a_closed_type_list_that_is_a_comparison_as_failed() {
    let (failed, codes) = with_expression_parser("a < b > c", |parser| {
        parser.failed_speculations.iter().copied().collect::<Vec<_>>()
    });
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].kind, SpeculationKind::TypeArgs);
    assert_eq!(failed[0].pos, 2, "the attempt starts at the `<`, byte 2");
}

#[test]
fn should_hand_back_the_nesting_report_from_a_placeholder() {
    let text = format!("$\"{{{}1{}}}\" ) ) ; }} garbage", "(".repeat(1100), ")".repeat(1100));
    let ((too_deep, at_end), codes) = on_compiler_stack(move || {
        with_expression_parser(&text, |parser| (parser.too_deep, parser.at_eof()))
    });
    assert!(too_deep, "the enclosing parser stops too");
    assert!(at_end, "the enclosing parser moves to the end of the input");
    assert_eq!(codes, vec!["E20009"], "no parser report follows the nesting report");
}

#[test]
fn should_report_a_crossing_inside_a_speculative_type_list() {
    let text = format!("f<{}i32{}>(x) ) ) ;", "W<".repeat(64), ">".repeat(64));
    let (too_deep, codes) = with_expression_parser(&text, |parser| parser.too_deep);
    assert!(too_deep);
    assert_eq!(codes, vec!["E20009"]);
}

#[test]
fn should_loop_over_a_long_run_of_misplaced_volatile() {
    let source = format!(
        "module m;\n{} func f(): void {{ {} return; }}\n",
        "volatile ".repeat(50_000),
        "volatile ".repeat(50_000)
    );
    let (program, codes) = parse(&source);
    assert_eq!(codes.len(), 100_000);
    assert!(codes.iter().all(|code| code == "E10208"));
    assert_eq!(first_func(&program).body.statements.len(), 1);
}

#[test]
fn should_keep_a_lambda_whose_template_has_a_syntax_error() {
    // A placeholder's own problems do not decide a speculative attempt: the
    // lambda is still read as a lambda, and the placeholder's error is
    // reported once.
    let (program, codes) =
        parse("module m;\nfunc main(): i32 {\n    let g = (x: i32) => $\"{x +}\";\n    return 0;\n}\n");
    assert_eq!(codes, vec!["E20000"]);
    let value = let_value(first_func(&program), "g");
    assert!(matches!(value.kind, ExprKind::Lambda { .. }), "the value is not a lambda");
}
