//! The expected events of the module initializer functions.

use super::{BodyEvents, BodyKey, Event, EventKind, EventSite, EventTarget, Manifest};
use crate::ir::actions::ActionPlan;
use crate::ir::concrete::Position;
use crate::types;

/// The expected events of every module's initializer function, one entry per
/// module in initialization order, zero-event entries included.
///
/// The emitter writes the initializer functions before any function body, so
/// a whole-program comparison lists these entries ahead of [`manifest`]'s.
/// An owned slot is spelled `init:N` by its position among the module's
/// owned slots in the order the initializer takes them over,
/// and an emptied position by that spelling and its `.field` and `[index]`
/// path. A binding's emptyings and the releases right after its store sit at
/// its own position; the releases at the function's end sit at the
/// terminator one past the last binding.
pub fn initializer_manifest(plan: &ActionPlan) -> Manifest {
    let recipe_ty = |id: Option<crate::ir::actions::RecipeId>| {
        id.and_then(|id| plan.recipes().get(id.0 as usize))
            .map(|recipe| types::type_key(&recipe.ty))
            .unwrap_or_default()
    };
    let bodies = plan
        .modules()
        .iter()
        .map(|(module, survivors)| {
            let inits: Vec<&crate::ir::actions::InitializerPlan> =
                plan.initializers().iter().filter(|init| &init.module == module).collect();
            let mut numbers = std::collections::BTreeMap::new();
            let mut types_of = std::collections::BTreeMap::new();
            for init in &inits {
                for id in init.registered() {
                    let next = numbers.len();
                    numbers.insert(id.clone(), next);
                    let recipe = init.slots().iter().find(|slot| &slot.id == id).and_then(|slot| slot.recipe);
                    types_of.insert(id.clone(), recipe_ty(recipe));
                }
            }
            let spelled = |id: &crate::ir::actions::SlotId, path: &str| match numbers.get(id) {
                Some(number) => format!("init:{number}{path}"),
                None => format!("init:?{path}"),
            };
            let at = |block: usize, position: Position| EventSite {
                block,
                position,
                path: Vec::new(),
                guard: Vec::new(),
                exit: None,
            };
            let release = |site: EventSite, id: &crate::ir::actions::SlotId| Event {
                site,
                kind: EventKind::Release,
                target: EventTarget::Place(spelled(id, "")),
                ty: types_of.get(id).cloned().unwrap_or_default(),
            };
            let mut events = Vec::new();
            for (block, init) in inits.iter().enumerate() {
                let save_end = |events: &mut Vec<Event>, after: usize| {
                    for save in init.saves().iter().filter(|save| save.after == after) {
                        let mut site = at(block, Position::Statement(0));
                        site.guard = save.guard.clone();
                        let (kind, ty) = if save.released {
                            (EventKind::ReleaseSave, types::type_key(&save.ty))
                        } else {
                            (EventKind::ClearSave, String::new())
                        };
                        events.push(Event { site, kind, target: EventTarget::Saved, ty });
                    }
                };
                for (index, clear) in init.clears().iter().enumerate() {
                    save_end(&mut events, index);
                    let mut site = at(block, Position::Statement(0));
                    site.guard = clear.guard.clone();
                    events.push(Event {
                        site,
                        kind: EventKind::Clear,
                        target: EventTarget::Place(spelled(&clear.slot, &clear.path)),
                        ty: String::new(),
                    });
                }
                save_end(&mut events, init.clears().len());
                for id in init.releases() {
                    events.push(release(at(block, Position::Statement(0)), id));
                }
            }
            for id in survivors {
                events.push(release(at(inits.len(), Position::Terminator), id));
            }
            BodyEvents {
                body: BodyKey::initializer(module),
                events,
            }
        })
        .collect();
    Manifest { bodies }
}
