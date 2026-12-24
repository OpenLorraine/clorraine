// A plan changed after it is made.
fn drop_none(body: &mut BodyPlan, site: &OperandSite) { body.forget_move(site); }
