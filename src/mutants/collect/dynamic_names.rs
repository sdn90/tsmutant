use std::collections::HashSet;

use oxc::semantic::Scoping;
use oxc::syntax::scope::{ScopeFlags, ScopeId};

pub fn scopes_with_dynamic_names(scoping: &Scoping) -> HashSet<ScopeId> {
    scoping
        .scope_descendants_from_root()
        .filter(|&scope| {
            let flags = scoping.scope_flags(scope);
            flags.intersects(ScopeFlags::DirectEval | ScopeFlags::With)
        })
        .flat_map(|scope| scoping.scope_ancestors(scope))
        .collect()
}
