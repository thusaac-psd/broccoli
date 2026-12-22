use std::collections::BTreeSet;

use broccoli_api_types::visibility::PluginOutage;

use super::Governed;

/// JSON paths to blank, dot-separated (e.g. `result.verdict`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldMask(BTreeSet<String>);

impl FieldMask {
    pub fn new(fields: impl IntoIterator<Item = String>) -> Self {
        Self(fields.into_iter().collect())
    }

    pub fn union(mut self, other: FieldMask) -> Self {
        self.0.extend(other.0);
        self
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// Whether blanking this mask blanks `path`: the mask names `path`
    /// itself or an object enclosing it.
    pub fn covers(&self, path: &str) -> bool {
        self.0.iter().any(|masked| {
            path.strip_prefix(masked.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Number of distinct field paths. Used by
    /// `plugin_query::query_plugins` to reapply `MAX_MASK_FIELDS` after
    /// [`Decision::meet`] has unioned masks from more than one plugin
    /// together - see that constant's doc comment.
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Reachability decision for one (subject, action, resource) triple.
///
/// Ordered `Allow > Redact > Withheld > Deny`. Combining decisions uses
/// [`Decision::meet`], which can only move down this order — that is what
/// makes "plugins may narrow, never widen" an algebraic property rather than
/// a documented promise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Redact(FieldMask),
    /// The resource is reachable, but a plugin that governs it cannot decide
    /// right now (`outage`). Only the fields the host decides alone are shown
    /// (see [`Governed`]), and of those not the ones `mask` names.
    Withheld {
        outage: PluginOutage,
        mask: FieldMask,
    },
    Deny,
}

impl Decision {
    pub fn meet(self, other: Decision) -> Decision {
        match (self, other) {
            (Decision::Deny, _) | (_, Decision::Deny) => Decision::Deny,
            (
                Decision::Withheld { outage, mask },
                Decision::Withheld {
                    outage: other,
                    mask: more,
                },
            ) => Decision::Withheld {
                outage: outage.worst(other),
                mask: mask.union(more),
            },
            (Decision::Withheld { outage, mask }, Decision::Redact(more))
            | (Decision::Redact(more), Decision::Withheld { outage, mask }) => Decision::Withheld {
                outage,
                mask: mask.union(more),
            },
            (w @ Decision::Withheld { .. }, Decision::Allow)
            | (Decision::Allow, w @ Decision::Withheld { .. }) => w,
            (Decision::Redact(a), Decision::Redact(b)) => Decision::Redact(a.union(b)),
            (Decision::Redact(m), Decision::Allow) | (Decision::Allow, Decision::Redact(m)) => {
                Decision::Redact(m)
            }
            (Decision::Allow, Decision::Allow) => Decision::Allow,
        }
    }

    pub fn is_denied(&self) -> bool {
        matches!(self, Decision::Deny)
    }

    /// The outage that keeps this decision from being made, if one does.
    pub fn outage(&self) -> Option<&PluginOutage> {
        match self {
            Decision::Withheld { outage, .. } => Some(outage),
            Decision::Allow | Decision::Redact(_) | Decision::Deny => None,
        }
    }

    /// Whether this decision keeps the value at `path` of a `T` from the
    /// viewer.
    pub fn hides<T: Governed>(&self, path: &str) -> bool {
        match self {
            Decision::Allow => false,
            Decision::Redact(mask) => mask.covers(path),
            Decision::Withheld { mask, .. } => mask.covers(path) || !T::host_decides(path),
            Decision::Deny => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(fields: &[&str]) -> FieldMask {
        FieldMask::new(fields.iter().map(|s| s.to_string()))
    }

    #[test]
    fn is_denied_true_only_for_deny() {
        // Redact is deliberately NOT denied - see the handler-site doc
        // comments this test's sibling HTTP-level tests pin (get_test_case,
        // download_attachment): a hypothetical Redact decision at those
        // sites degenerates to Allow because the response is built without
        // going through `Visible<T>`/`into_masked_json`. If `is_denied`
        // ever started treating `Redact` as denied, those sites would start
        // 404ing viewers who should merely be un-redactable there.
        assert!(Decision::Deny.is_denied());
        assert!(!Decision::Allow.is_denied());
        assert!(!Decision::Redact(mask(&["x"])).is_denied());
    }

    #[test]
    fn a_mask_covers_its_paths_and_everything_under_them() {
        let m = mask(&["result", "status"]);
        assert!(m.covers("status"));
        assert!(m.covers("result"));
        assert!(m.covers("result.verdict"));
        assert!(!m.covers("statuses"));
        assert!(!m.covers("verdict"));
        assert!(!mask(&["result.verdict"]).covers("result"));
    }

    struct Shape;
    impl Governed for Shape {
        const HOST_DECIDED: Option<&'static [&'static str]> = Some(&["id", "language"]);
    }

    fn withheld(fields: &[&str]) -> Decision {
        Decision::Withheld {
            outage: PluginOutage::Unavailable,
            mask: mask(fields),
        }
    }

    #[test]
    fn hides_is_false_for_allow_and_true_for_deny() {
        assert!(!Decision::Allow.hides::<Shape>("status"));
        assert!(Decision::Deny.hides::<Shape>("status"));
        assert!(Decision::Redact(mask(&["status"])).hides::<Shape>("status"));
        assert!(!Decision::Redact(mask(&["verdict"])).hides::<Shape>("status"));
    }

    #[test]
    fn withheld_hides_all_but_the_host_decided_fields_left_unmasked() {
        let d = withheld(&["language"]);
        assert!(!d.hides::<Shape>("id"));
        assert!(d.hides::<Shape>("language"));
        assert!(d.hides::<Shape>("status"));
        assert!(d.hides::<Shape>("result.verdict"));
    }

    #[test]
    fn withheld_sits_between_redact_and_deny() {
        assert_eq!(Decision::Allow.meet(withheld(&[])), withheld(&[]));
        assert_eq!(
            Decision::Redact(mask(&["x"])).meet(withheld(&["y"])),
            withheld(&["x", "y"])
        );
        assert_eq!(
            withheld(&["y"]).meet(Decision::Redact(mask(&["x"]))),
            withheld(&["x", "y"])
        );
        assert_eq!(withheld(&[]).meet(Decision::Deny), Decision::Deny);
        let disabled = Decision::Withheld {
            outage: PluginOutage::Disabled {
                plugin_id: "p".into(),
            },
            mask: mask(&[]),
        };
        assert_eq!(withheld(&[]).meet(disabled.clone()), disabled);
        assert_eq!(disabled.clone().meet(withheld(&[])), disabled);
    }

    #[test]
    fn redact_meets_redact_by_union_of_masks() {
        let a = Decision::Redact(mask(&["result.verdict"]));
        let b = Decision::Redact(mask(&["result.score"]));
        assert_eq!(
            a.meet(b),
            Decision::Redact(mask(&["result.verdict", "result.score"]))
        );
    }

    /// Every decision over two fields and two outages, one of each kind of
    /// disagreement a pair of plugins can have.
    fn every_decision() -> Vec<Decision> {
        let masks = [mask(&[]), mask(&["id"]), mask(&["result"])];
        let masks = masks
            .iter()
            .flat_map(|a| masks.iter().map(|b| a.clone().union(b.clone())));
        let mut all = vec![Decision::Allow, Decision::Deny];
        for mask in masks {
            all.push(Decision::Redact(mask.clone()));
            for outage in [
                PluginOutage::Unavailable,
                PluginOutage::Disabled {
                    plugin_id: "p".into(),
                },
                PluginOutage::Disabled {
                    plugin_id: "q".into(),
                },
            ] {
                all.push(Decision::Withheld {
                    outage,
                    mask: mask.clone(),
                });
            }
        }
        all
    }

    /// The rule the whole visibility layer rests on: combining two decisions
    /// hides exactly what either hides, so a plugin narrows what the host
    /// shows and never widens it.
    #[test]
    fn a_meet_hides_exactly_what_either_decision_hides() {
        for a in every_decision() {
            for b in every_decision() {
                let both = a.clone().meet(b.clone());
                assert_eq!(both.is_denied(), a.is_denied() || b.is_denied());
                for path in ["id", "language", "result", "result.verdict", "status"] {
                    assert_eq!(
                        both.hides::<Shape>(path),
                        a.hides::<Shape>(path) || b.hides::<Shape>(path),
                        "{path}: {a:?} meet {b:?}"
                    );
                }
            }
        }
    }

    /// The order plugins answer in, and one answering twice, changes nothing.
    #[test]
    fn meet_ignores_the_order_and_repetition_of_decisions() {
        let all = every_decision();
        for a in &all {
            assert_eq!(&a.clone().meet(a.clone()), a);
            assert_eq!(&a.clone().meet(Decision::Allow), a);
            for b in &all {
                let ab = a.clone().meet(b.clone());
                assert_eq!(ab, b.clone().meet(a.clone()));
                for c in &all {
                    assert_eq!(
                        ab.clone().meet(c.clone()),
                        a.clone().meet(b.clone().meet(c.clone())),
                        "{a:?}, {b:?}, {c:?}"
                    );
                }
            }
        }
    }
}
