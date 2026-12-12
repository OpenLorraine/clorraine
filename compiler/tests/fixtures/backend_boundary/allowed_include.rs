const SHIM: &str = include_str!("../../runtime/shim_host.c");
const NAMES: &str = include_str!("codegen/c_names.txt");
use clc_front::backend::types::Ty;
// use clc_front as front;
const EXAMPLE: &str = r#"include!("../../front/src/lib.rs"); clc_front::sema::check()"#;
use clc_front::{backend as facade};
fn enabled(feature: bool) -> bool { feature }
