//! Unit tests of the recorded instances and their obligations.

use super::*;

#[test]
fn instances_deduplicate_by_function_and_type_arguments() {
    let mut mono = Monomorphization::default();
    let first = Instance {
        function: "identity".to_owned(),
        args: vec![crate::types::Ty::i32_ty()],
    };
    assert!(mono.record(first.clone()));
    assert!(!mono.record(first.clone()));
    assert!(mono.record(Instance {
        function: "identity".to_owned(),
        args: vec![crate::types::Ty::scalar(crate::ops::ScalarType::U8)],
    }));
    assert_eq!(mono.instances().len(), 2);
    assert_eq!(first.dedupe_key(), "identity<i32>");
}

#[test]
fn struct_instances_deduplicate_by_name_and_arguments() {
    let mut mono = Monomorphization::default();
    let first = StructInstance {
        name: "Pair".to_owned(),
        args: vec![crate::types::Ty::i32_ty()],
    };
    assert!(mono.record_struct(first.clone()));
    assert!(!mono.record_struct(first.clone()));
    assert!(mono.record_struct(StructInstance {
        name: "Pair".to_owned(),
        args: vec![crate::types::Ty::usize_ty()],
    }));
    assert_eq!(mono.struct_instances().len(), 2);
    assert_eq!(first.dedupe_key(), "Pair<i32>");
}

#[test]
fn copy_obligations_name_their_instantiation() {
    let mut mono = Monomorphization::default();
    mono.require_copy(CopyObligation {
        function: "append".to_owned(),
        instance: "append<u8>".to_owned(),
        parameter: "value".to_owned(),
        ty: "u8".to_owned(),
    });
    assert_eq!(mono.obligations().len(), 1);
    assert_eq!(mono.obligations()[0].instance, "append<u8>");
}
