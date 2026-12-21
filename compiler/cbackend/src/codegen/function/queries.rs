//! Pure spelling query shared across emission: the object text of a rendered
//! target.

/// The object a rendered target addresses when the target spells its address.
///
/// An element target rendered from its address (`*(&(a[i]))`) names the same
/// object as the bare lvalue (`a[i]`), so the branch compares against the
/// object instead of emitting an address comparison the C compiler folds to a
/// tautology.
pub(in crate::codegen) fn target_object_text(target_c: &str) -> &str {
    let mut text = target_c;
    loop {
        if let Some(inner) = text
            .strip_prefix("*(&(")
            .and_then(|rest| rest.strip_suffix("))"))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix("&(")
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        if let Some(inner) = text
            .strip_prefix('(')
            .and_then(|rest| rest.strip_suffix(')'))
        {
            text = inner;
            continue;
        }
        return text;
    }
}
