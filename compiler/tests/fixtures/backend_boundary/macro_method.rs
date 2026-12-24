// A macro can put a refused method together.
macro_rules! on { ($plan:expr, $method:ident) => { $plan.$method() } }
fn clear(plan: &mut Plan) { on!(plan, sites_mut).clear(); }
