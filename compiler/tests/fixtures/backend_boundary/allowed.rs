// What the backend may write.
const SHIM: &str = include_str!("../../runtime/shim_host.c");
const NAMES: &str = include_str!("codegen/c_names.txt");
use clc_ir::plan::{PlanView, RecipeId};
use clc_ir::types::{self, Ty};
use clc_ir::{decls as records, ops::Mode};
const EXAMPLE: &str = r#"include!("../../front/src/lib.rs"); clc_front::sema::check(); clc_ir::build::recipe_id(0)"#;
fn enabled(feature: bool, build: bool) -> bool { feature && build }
fn recipe(plan: PlanView<'_>, id: RecipeId) -> bool { plan.recipe(id).helper().is_some() }
