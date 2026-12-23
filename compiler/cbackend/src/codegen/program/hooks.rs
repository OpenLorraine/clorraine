//! The support for synchronous hooks: the environment stack, and one
//! trampoline per capturing callback and one wrapper per hook call site.

use std::collections::BTreeSet;

use clc_front::backend::ir::{CallbackPlan, HookPlan};
use clc_front::backend::types::{Ty, TyKind};

use super::super::ctree::expr::{BinaryToken, CExpr, PrefixToken};
use super::super::ctree::ident::{CIdent, CTypeName};
use super::super::ctree::item::{CItem, CMember, Storage};
use super::super::ctree::stmt::CStmt;
use super::super::ctree::ty::{CDeclarator, CType};
use super::super::render::runtime_call;
use super::super::types::value_type;
use super::super::Emitter;

/// The names the environment stack defines, the variable first.
pub(super) const SUPPORT: &[&str] = &[TOP, PUSH, POP, FIND];

/// The variable that points to the newest node of the stack.
const TOP: &str = "cl_hook_env_top";

/// The function that puts a node on the stack.
const PUSH: &str = "cl_hook_env_push";

/// The function that takes the newest node off the stack.
const POP: &str = "cl_hook_env_pop";

/// The function that finds the environment of a hook.
const FIND: &str = "cl_hook_env_find";

/// The struct tag of a node of the stack.
const NODE: &str = "ClHookEnvNode";

impl<'a> Emitter<'a> {
    /// Writes the callback environment stack, trampolines, and wrappers.
    ///
    /// The stack is a linked list of caller-frame nodes; no heap allocation is
    /// involved. One trampoline is emitted per capturing callback and one
    /// wrapper per hook call site. Both are `static`: they are reached only
    /// through the generated call, never by name from another unit.
    pub(in crate::codegen) fn emit_hook_support(&mut self) {
        let wrappers = self.hooks();
        if wrappers.is_empty() {
            return;
        }
        // The environment-stack support exists for the program's hook
        // lambdas, so each of its items is mapped to the first one's line.
        let first_site = wrappers.first().and_then(|wrapper| wrapper.callbacks.first()).map(|callback| callback.closure.id);
        for item in environment_stack() {
            if let Some(site) = first_site {
                self.emit_lambda_line_directive(site);
            }
            self.item(&item);
        }
        self.item(&CItem::blank());
        let mut emitted_trampolines = BTreeSet::new();
        for callback in wrappers.iter().flat_map(|wrapper| &wrapper.callbacks) {
            if emitted_trampolines.insert(callback.hook_id) {
                self.emit_hook_trampoline(callback);
            }
        }
        for wrapper in wrappers {
            self.emit_hook_wrapper(wrapper);
        }
    }

    /// The C symbol of one callback trampoline.
    pub(super) fn hook_trampoline_symbol(&self, callback: &CallbackPlan) -> CIdent {
        CIdent::hook_trampoline(callback.hook_id)
    }

    /// The exact declared signature of one callback trampoline.
    ///
    /// The trampoline is the function pointer the C hook receives, so its
    /// parameters and return use the `ffi` ABI spelling. The accepted
    /// signature set guarantees the lifted lambda's language spelling is
    /// ABI-compatible; on m68k `LONG` and `i32` are distinct C spellings of
    /// the same width, and only the ABI spelling converts to the hook's
    /// function-pointer type without a warning.
    pub(super) fn hook_trampoline_signature(&self, callback: &CallbackPlan) -> CDeclarator {
        let closure = &callback.closure;
        let params = self.numbered_parameters("a", closure.params.iter());
        let ty = CType::function(self.named_ffi_type(&closure.returns), params);
        CDeclarator::named(ty, self.hook_trampoline_symbol(callback))
    }

    /// Parameters of `ffi` types, named by `prefix` and their positions.
    fn numbered_parameters<'t>(&self, prefix: &'static str, types: impl Iterator<Item = &'t Ty>) -> Vec<CDeclarator> {
        types.enumerate().map(|(index, ty)| CDeclarator::named(self.named_ffi_type(ty), CIdent::numbered(prefix, index))).collect()
    }

    /// The C ABI type of an `ffi` type, where the parameters of a function
    /// pointer have names.
    fn named_ffi_type(&self, ty: &Ty) -> CType {
        match &self.substitute(ty).kind {
            TyKind::Func(signature) => {
                let params = self.numbered_parameters("a", signature.params.iter().map(|param| &param.ty));
                CType::pointer(CType::function(self.named_ffi_type(&signature.returns), params))
            }
            _ => self.ffi_ctype(ty),
        }
    }

    /// Writes the trampoline that finds its environment and calls the lambda.
    fn emit_hook_trampoline(&mut self, callback: &CallbackPlan) {
        let closure = &callback.closure;
        let environment = CType::name(CTypeName::tagged(&CIdent::environment(callback.hook_id, None)));
        let env = || CExpr::name(CIdent::runtime("__env"));
        let find = runtime_call(FIND, vec![CExpr::integer(callback.hook_id as i128)]);
        let found = CExpr::cast(CType::pointer(environment.clone()), find);
        let message = [&b"E11215"[..], b"callback invoked after its C hook returned"].map(CExpr::string).to_vec();
        let trap = CStmt::expression(8, runtime_call("cl_trap", message));
        let mut body = vec![
            CStmt::declaration(4, CDeclarator::named(CType::attached_pointer(environment), CIdent::runtime("__env")), Some(found)),
            CStmt::branch(4, CExpr::prefix(PrefixToken::Not, env()), vec![trap], None),
        ];
        let arguments = closure.params.iter().enumerate().map(|(index, ty)| {
            let argument = CExpr::name(CIdent::numbered("a", index));
            let language = value_type(&self.substitute(ty), self.types);
            if language.same_c(&self.ffi_ctype(ty)) {
                return argument;
            }
            let argument = CExpr::group(argument);
            if matches!(ty.kind, TyKind::Func(_)) {
                // A function-pointer parameter uses the same `void (*)(void)`
                // intermediate the call boundary uses, so the strict
                // `-Wcast-function-type` warning stays off.
                let untyped = CType::pointer(CType::function(CType::name(CTypeName::builtin("void")), Vec::new()));
                return CExpr::cast(language, CExpr::cast(untyped, argument));
            }
            CExpr::cast(language, argument)
        });
        let arguments = std::iter::once(env()).chain(arguments).collect();
        let call = CExpr::call(CExpr::name(CIdent::lambda(callback.hook_id, None)), arguments);
        body.push(if closure.returns.is_void() {
            CStmt::expression(4, call)
        } else {
            let abi = self.ffi_ctype(&closure.returns);
            let same = value_type(&self.substitute(&closure.returns), self.types).same_c(&abi);
            CStmt::ret(4, Some(if same { call } else { CExpr::cast(abi, call) }))
        });
        self.emit_lambda_line_directive(closure.id);
        let signature = self.hook_trampoline_signature(callback);
        self.items([CItem::function(Storage::Static, signature, body), CItem::blank()]);
    }

    /// The signature of a hook wrapper.
    ///
    /// The original `ffi` parameters keep their ABI spelling, so the wrapper
    /// forwards exactly what the C prototype expects. Each callback adds one
    /// pointer to its generated environment struct.
    pub(super) fn hook_wrapper_signature(&self, wrapper: &HookPlan) -> CDeclarator {
        let mut params = self.numbered_parameters("p", wrapper.params.iter());
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            let environment = CTypeName::tagged(&CIdent::environment(callback.hook_id, None));
            params.push(CDeclarator::named(CType::attached_pointer(CType::name(environment)), CIdent::numbered("env", index)));
        }
        let ty = CType::function(self.named_ffi_type(&wrapper.returns), params);
        CDeclarator::named(ty, CIdent::hook_wrapper(wrapper.id))
    }

    /// Writes one wrapper that installs the callback environments and forwards.
    fn emit_hook_wrapper(&mut self, wrapper: &HookPlan) {
        let result = || CIdent::runtime("__cl_hook_result");
        let node = |index| CIdent::numbered("n", index);
        let node_address = |index| CExpr::prefix(PrefixToken::AddressOf, CExpr::name(node(index)));
        let returns = !wrapper.returns.is_void();
        let mut body = Vec::new();
        if returns {
            body.push(CStmt::declaration(4, CDeclarator::named(self.named_ffi_type(&wrapper.returns), result()), None));
        }
        for (index, callback) in wrapper.callbacks.iter().enumerate() {
            let hook = CExpr::integer(callback.hook_id as i128);
            let environment = CExpr::name(CIdent::numbered("env", index));
            body.push(CStmt::declaration(4, CDeclarator::named(node_type(), node(index)), None));
            body.push(CStmt::expression(4, runtime_call(PUSH, vec![node_address(index), hook, environment])));
        }
        let arguments = (0..wrapper.params.len()).map(|index| CExpr::name(CIdent::numbered("p", index))).collect();
        let call = CExpr::call(CExpr::name(CIdent::ffi(&wrapper.callee)), arguments);
        body.push(CStmt::expression(4, if returns { CExpr::assign(CExpr::name(result()), call) } else { call }));
        for index in (0..wrapper.callbacks.len()).rev() {
            body.push(CStmt::expression(4, runtime_call(POP, vec![node_address(index)])));
        }
        if returns {
            body.push(CStmt::ret(4, Some(CExpr::name(result()))));
        }
        if let Some(callback) = wrapper.callbacks.first() {
            self.emit_lambda_line_directive(callback.closure.id);
        }
        let signature = self.hook_wrapper_signature(wrapper);
        self.items([CItem::function(Storage::Static, signature, body), CItem::blank()]);
    }
}

/// The type of a node of the environment stack.
fn node_type() -> CType {
    CType::name(CTypeName::tagged(&CIdent::runtime(NODE)))
}

/// The environment stack: its node, its variable, and the functions that push,
/// pop and find.
fn environment_stack() -> [CItem; 5] {
    let builtin = |name| CType::name(CTypeName::builtin(name));
    let node_pointer = || CType::attached_pointer(node_type());
    let untyped = || CType::attached_pointer(builtin("void"));
    let declared = |ty, name| CDeclarator::named(ty, CIdent::runtime(name));
    let id = || declared(builtin("unsigned long"), "id");
    let variable = |name| CExpr::name(CIdent::runtime(name));
    let field = |name| CExpr::arrow(variable("node"), CIdent::runtime(name));
    let set = |target, value| CStmt::expression(4, CExpr::assign(target, value));
    let function = |returns, name, params, body| {
        CItem::function(Storage::Static, CDeclarator::named(CType::function(returns, params), CIdent::runtime(name)), body)
    };
    let members = [id(), declared(untyped(), "env"), declared(node_pointer(), "prev")];
    let found = CExpr::binary(BinaryToken::Equal, field("id"), variable("id"));
    let step = CStmt::expression(8, CExpr::assign(variable("node"), field("prev")));
    [
        CItem::structure(CIdent::runtime(NODE), members.into_iter().map(|member| CMember::new(member, false)).collect()),
        CItem::global(Storage::Static, declared(node_pointer(), TOP), false, None),
        function(
            builtin("void"),
            PUSH,
            vec![declared(node_pointer(), "node"), id(), declared(untyped(), "env")],
            vec![
                set(field("id"), variable("id")),
                set(field("env"), variable("env")),
                set(field("prev"), variable(TOP)),
                set(variable(TOP), variable("node")),
            ],
        ),
        function(
            builtin("void"),
            POP,
            vec![declared(node_pointer(), "node")],
            vec![set(variable(TOP), field("prev"))],
        ),
        function(
            untyped(),
            FIND,
            vec![id()],
            vec![
                CStmt::declaration(4, declared(node_pointer(), "node"), Some(variable(TOP))),
                CStmt::while_loop(
                    4,
                    variable("node"),
                    vec![CStmt::inline_branch(8, found, vec![CStmt::ret(8, Some(field("env")))]), step],
                ),
                CStmt::ret(4, Some(CExpr::integer(0))),
            ],
        ),
    ]
}
