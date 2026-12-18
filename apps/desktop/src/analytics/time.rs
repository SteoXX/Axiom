use super::*;
use axiom_background::workflows::{Command, Reply};
use axiom_engine::analytics::{ActiveTime, Method, Work};

fn parse(seconds: &str, method: Method) -> Result<Option<ActiveTime>, Error> {
    let value = seconds.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if !value.bytes().all(|n| n.is_ascii_digit()) {
        return Err(Error::Invalid);
    }
    let seconds = value
        .parse::<u64>()
        .ok()
        .filter(|n| i64::try_from(*n).is_ok())
        .ok_or(Error::Invalid)?;
    Ok(Some(ActiveTime { seconds, method }))
}

#[component]
pub(super) fn OperatorTime(
    project: ProjectId,
    run: RunId,
    work: Work,
    language: Language,
    archived: bool,
    saved: EventHandler<()>,
) -> Element {
    let l = language;
    let mut seconds = use_signal(|| {
        work.active
            .map(|t| t.seconds.to_string())
            .unwrap_or_default()
    });
    let mut method = use_signal(|| work.active.map_or(Method::Measured, |t| t.method));
    let mut working = use_signal(|| false);
    let mut error = use_signal(|| None);
    let active = parse(&seconds.read(), method());
    let invalid = active.is_err();
    let changed = active != Ok(work.active);
    let submit = move |_| {
        let Ok(value) = parse(&seconds.peek(), *method.peek()) else {
            return;
        };
        if *working.peek() || value == work.active || archived {
            return;
        }
        working.set(true);
        error.set(None);
        spawn(async move {
            let change = Work {
                active: value,
                ..work
            };
            let reply = crate::lifecycle::submit(Command::ActiveTime(project, run, change)).await;
            match reply {
                Ok(Reply::ActiveTime(Ok(_))) => saved.call(()),
                Ok(Reply::ActiveTime(Err(e))) => error.set(Some(e)),
                _ => error.set(Some(Error::Storage)),
            }
            working.set(false);
        });
    };
    let measured = l.translated("Measured", "Misurato");
    let estimated = l.translated("Estimated", "Stimato");
    rsx! {
        div {class:"active-time","data-time-revision":"{work.revision}",
            h3 {{l.translated("Hands-on time","Tempo di intervento")}}
            small {{l.translated("Include setup, approvals and corrections. Leave blank for unknown.","Includi configurazione, approvazioni e correzioni. Lascia vuoto se sconosciuto.")}}
            fieldset {disabled:archived||working(),
                label {{l.translated("Active seconds","Secondi attivi")}
                    input {id:"analytics-seconds",r#type:"text",inputmode:"numeric",value:"{seconds}",placeholder:"—",aria_invalid:invalid,
                        oninput:move |e|{seconds.set(e.value());error.set(None);}
                    }
                }
                label {{l.translated("Source","Origine")}
                    select {id:"analytics-method",value:if method()==Method::Measured {"measure"}else{"estimate"},
                        onchange:move|e|{
                            method.set(if e.value()=="estimate" {Method::Estimated}else{Method::Measured});error.set(None);
                        },
                        option {value:"measure","{measured}"} option {value:"estimate","{estimated}"}
                    }
                }
                button {id:"analytics-save",disabled:invalid||!changed,onclick:submit,
                    if changed && active==Ok(None) {{l.translated("Clear","Cancella")}}
                    else {{l.translated("Save time","Salva tempo")}}
                }
            }
            if let Some(e)=active.err().or(error()) {
                small {role:"alert",class:"notice","{l.analytics_error(e)}"}
            }else if !changed && let Some(value)=work.active {
                small {role:"status",class:"metric-positive",
                    if value.method==Method::Measured {"{measured}"}else{"{estimated}"} " · {value.seconds} s"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_recorded_zero_is_zero() {
        assert_eq!(parse("  ", Method::Measured), Ok(None));
        assert_eq!(
            parse("0", Method::Estimated),
            Ok(Some(ActiveTime {
                seconds: 0,
                method: Method::Estimated
            }))
        );
        for bad in ["-3", "12.5", "3e2", "9223372036854775808"] {
            assert_eq!(parse(bad, Method::Measured), Err(Error::Invalid));
        }
    }
}
