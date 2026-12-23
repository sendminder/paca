//! Synchronous handlers cannot yield to the runtime while evaluating an expression.
//! Bound the static expansion of their call graph, including repeated calls to the same helper.
use super::*;
use crate::contract::Contract;

const MAX_FRAMES: usize = 64;
const MAX_WORK: usize = 1_000_000;

#[derive(Default)]
pub(super) struct Body {
    pub steps: usize,
    pub calls: Vec<Name>,
}

#[derive(Clone, Copy)]
struct Cost {
    frames: usize,
    steps: usize,
}

pub(super) fn validate(
    contract: &Contract,
    functions: &BTreeMap<&str, &Function>,
    bodies: &BTreeMap<&str, Body>,
) -> Result<()> {
    let mut cache = BTreeMap::new();
    for service in &contract.services {
        for method in &service.methods {
            let root = &functions[method.handler.as_str()].name;
            cost(root, bodies, &mut cache, 0)?;
        }
    }
    Ok(())
}

// None denotes a node on the current path. A finished node has a cached upper
// bound so checking a diamond-shaped graph stays linear in its edges (plus lookup).
fn cost(
    at: &Name,
    bodies: &BTreeMap<&str, Body>,
    cache: &mut BTreeMap<String, Option<Cost>>,
    depth: usize,
) -> Result<Cost> {
    if let Some(known) = cache.get(&at.text) {
        return known.ok_or_else(|| {
            Diagnostic::new(
                "E0403",
                at.span,
                format!(
                    "웹 처리 함수에서 '{}'을 통한 재귀 호출을 사용할 수 없습니다.",
                    at.text
                ),
            )
        });
    }
    let limit = || {
        Diagnostic::new(
            "E0102",
            at.span,
            "웹 처리 함수의 호출 깊이 또는 정적 연산 한도를 초과했습니다.",
        )
    };
    if depth >= MAX_FRAMES {
        return Err(limit());
    }
    cache.insert(at.text.clone(), None);
    let body = &bodies[at.text.as_str()];
    let mut total = Cost {
        steps: body.steps,
        frames: 1,
    };
    for target in &body.calls {
        let inner = cost(target, bodies, cache, depth + 1)?;
        total.frames = total.frames.max(1 + inner.frames);
        total.steps = total.steps.saturating_add(inner.steps);
        if total.steps > MAX_WORK || total.frames > MAX_FRAMES {
            return Err(limit());
        }
    }
    cache.insert(at.text.clone(), Some(total));
    Ok(total)
}
