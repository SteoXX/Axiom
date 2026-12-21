use axiom_engine::{
    decisions::*,
    implementation::CommitId,
    settings::{EffectiveSettings, Flag, Settings},
};

fn settings(autonomy: Autonomy, merge: bool) -> EffectiveSettings {
    let mut prefs = Settings::default();
    prefs.project.autonomy = Some(autonomy);
    prefs.project.flags.insert(Flag::AutomaticMerge, merge);
    prefs.effective().unwrap()
}

fn policy(settings: &EffectiveSettings) -> Policy<'_> {
    Policy {
        settings,
        permitted: true,
        paid_usage_allowed_or_unused: true,
        within_limits: true,
        material_ambiguity: false,
    }
}

fn current(candidate: &CommitId) -> Gates<'_> {
    Gates {
        candidate,
        verified: Some(candidate),
        required_criteria_verified: true,
        blocking_findings_resolved: true,
        review: Review::Passed(candidate),
        effects_resolved: true,
        destination_allowed: true,
        branch_rules_pass: true,
    }
}

#[test]
fn each_mode_distinguishes_plans_stages_publication_and_project_merge_opt_in() {
    use Action::*;
    use Autonomy::*;
    use Outcome::*;
    let head = CommitId::try_from("b".repeat(40)).unwrap();
    let gates = current(&head);
    assert_eq!(Autonomy::default(), Autonomous);
    for (mode, simple, complex, major, pr, merge) in [
        (Assisted, Confirm, Confirm, Confirm, Confirm, Confirm),
        (Supervised, Confirm, Confirm, Continue, Confirm, Confirm),
        (Autonomous, Continue, Confirm, Continue, Continue, Confirm),
        (
            FullAutonomous,
            Continue,
            Continue,
            Continue,
            Continue,
            Continue,
        ),
    ] {
        let frozen = settings(mode, true);
        assert_eq!(frozen.permits_feature_automation(), simple == Continue);
        let mut strict = frozen.clone();
        strict.flags.get_mut(&Flag::ConfirmEveryPlan).unwrap().value = true;
        assert!(!strict.permits_feature_automation());
        let p = policy(&frozen);
        assert_eq!(
            p.evaluate(Plan {
                complex: false,
                require_confirmation: false
            }),
            simple
        );
        assert_eq!(
            p.evaluate(Plan {
                complex: true,
                require_confirmation: false
            }),
            complex
        );
        assert_eq!(
            p.evaluate(Plan {
                complex: false,
                require_confirmation: true
            }),
            Confirm
        );
        assert_eq!(p.evaluate(Routine), Continue);
        assert_eq!(p.evaluate(MajorStage), major);
        assert_eq!(p.evaluate(PullRequest(gates)), pr);
        // A later opt-in cannot silently grant an earlier run permission.
        assert_eq!(
            policy(&settings(mode, false)).evaluate(Merge {
                gates,
                project_opt_in: true
            }),
            Confirm
        );
        assert_eq!(
            p.evaluate(Merge {
                gates,
                project_opt_in: false
            }),
            Confirm
        );
        assert_eq!(
            p.evaluate(Merge {
                gates,
                project_opt_in: true
            }),
            merge
        );
    }
}

#[test]
fn no_mode_overrides_a_hard_limit_ambiguity_or_outdated_evidence() {
    use Autonomy::*;
    use Outcome::*;
    let head = CommitId::try_from("b".repeat(40)).unwrap();
    let other = CommitId::try_from("a".repeat(40)).unwrap();
    let good = current(&head);
    for mode in [Assisted, Supervised, Autonomous, FullAutonomous] {
        let frozen = settings(mode, true);
        let p = policy(&frozen);
        for opted_in in [true, false] {
            let merge = |gates| Action::Merge {
                gates,
                project_opt_in: opted_in,
            };
            assert_eq!(
                Policy {
                    permitted: false,
                    ..p
                }
                .evaluate(merge(good)),
                Blocked(Block::Permission)
            );
            assert_eq!(
                Policy {
                    paid_usage_allowed_or_unused: false,
                    ..p
                }
                .evaluate(merge(good)),
                Blocked(Block::PaidUsage)
            );
            assert_eq!(
                Policy {
                    within_limits: false,
                    ..p
                }
                .evaluate(merge(good)),
                Blocked(Block::Limit)
            );
            assert_eq!(
                Policy {
                    material_ambiguity: true,
                    ..p
                }
                .evaluate(merge(good)),
                Clarify
            );
            for invalid in [
                Gates {
                    required_criteria_verified: false,
                    ..good
                },
                Gates {
                    blocking_findings_resolved: false,
                    ..good
                },
                Gates {
                    verified: None,
                    ..good
                },
                Gates {
                    verified: Some(&other),
                    ..good
                },
                Gates {
                    review: Review::Required,
                    ..good
                },
                Gates {
                    review: Review::Passed(&other),
                    ..good
                },
                Gates {
                    destination_allowed: false,
                    ..good
                },
                Gates {
                    effects_resolved: false,
                    ..good
                },
                Gates {
                    branch_rules_pass: false,
                    ..good
                },
            ] {
                assert_eq!(p.evaluate(merge(invalid)), Blocked(Block::Evidence));
                assert_eq!(
                    p.evaluate(Action::PullRequest(invalid)),
                    Blocked(Block::Evidence)
                );
            }
        }
    }
}

#[test]
fn explicit_settings_can_only_tighten_plan_confirmation() {
    for mode in [Autonomy::Autonomous, Autonomy::FullAutonomous] {
        let mut prefs = Settings::default();
        prefs.project.autonomy = Some(mode);
        prefs.project.flags.insert(Flag::ConfirmEveryPlan, true);
        let frozen = prefs.effective().unwrap();
        for complex in [true, false] {
            assert_eq!(
                policy(&frozen).evaluate(Action::Plan {
                    complex,
                    require_confirmation: false
                }),
                Outcome::Confirm
            );
        }
    }
    let mut prefs = Settings::default();
    prefs.next_run.flags.insert(Flag::ConfirmEveryPlan, false);
    assert_eq!(
        policy(&prefs.effective().unwrap()).evaluate(Action::Plan {
            complex: true,
            require_confirmation: false
        }),
        Outcome::Confirm
    );
}
