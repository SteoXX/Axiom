// Offline design study. All data, actions and provider outcomes are fictional.
const query = new URLSearchParams(location.search);
const ledger = query.get("design") === "b";
const scene = query.get("scene") || "overview";
const it = query.get("lang") === "it";
const t = (en, italian) => (it ? italian : en);
document.documentElement.lang = it ? "it" : "en";
document.body.className = ledger ? "ledger" : "canvas";
const paths = {
    overview: "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z",
    project: "M2 6q0-2 2-2h6l2 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2z M2 10h20",
    new: "M4 12h16M12 4v16",
    run: "M4 5v5h5 M4 10a9 9 0 1 1 0 6 M12 7v5l3 2",
    pipeline:
        "M2 10h5v5H2z M17 3h5v5h-5z M17 16h5v5h-5z M7 12.5h2q3 0 3-3v-1q0-3 3-3h2 M9 12.5q3 0 3 3q0 3 3 3h2",
    inbox: "M2 13l4-9h12l4 9v7H2z M2 13h6l2 3h4l2-3h6",
    branch: "M6 3v12m0 0a3 3 0 1 1 0 6a3 3 0 1 1 0-6m0 0q12 0 12-6m0 0a3 3 0 1 1 0-6a3 3 0 1 1 0 6",
    agents: "M12 2l9 5v10l-9 5-9-5V7z M3 7l9 5 9-5 M12 12v10 M7.5 4.5l9 5",
    providers: "M5 8h14v3a7 7 0 0 1-14 0z M9 3v5m6-5v5m-3 10v4",
    env: "M3 4h18v13H3zM8 21h8m-4-4v4",
    analytics: "M4 20V9m5 11V4m5 16v-6m5 6V7",
    settings:
        "M3 7h3m5 0h10M3 17h10m5 0h3M6 7a2.5 2.5 0 1 1 5 0a2.5 2.5 0 1 1-5 0M13 17a2.5 2.5 0 1 1 5 0a2.5 2.5 0 1 1-5 0",
    down: "M6 9l6 6 6-6",
    right: "M9 6l6 6-6 6",
    arrow: "M3 12h17m-6-6 6 6-6 6",
    check: "M4 12l5 5L20 6",
    clock: "M12 7v5l3 2M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0",
    done: "M8 12l3 3 5-6 M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0",
    active: "M2 12h5l3-8 4 16 3-8h5",
    error: "M12 8v5m0 3v.1 M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0",
    front: "M3 4h18v16H3zM3 9h18M10 9v11",
    back: "M3 4h18v6H3zM3 14h18v6H3zM7 7h1m-1 10h1",
    brief: "M5 3h10l4 4v14H5z M14 3v5h5M9 12h6m-6 4h4",
    plan: "M3 6l9-4 9 4-9 4z M3 11l9 4 9-4 M3 16l9 4 9-4",
    verify: "M12 2l8 3v6q0 7-8 11-8-4-8-11V5z M8 11l3 3 5-6",
    approval: "M5 22V4q4-3 8 0t8 0v10q-4 3-8 0t-8 0",
    pause: "M8 5v14m8-14v14",
    stop: "M5 5h14v14H5z",
    list: "M3 6h1m5 0h12M3 12h1m5 0h12M3 18h1m5 0h12",
    minus: "M5 12h14",
    fit: "M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6",
    offline: "M3 3l18 18 M3 10l3-2m4-2q7-1 11 4 M7 14l3-2m5 0 2 2m-6 4h2",
    clip: "M18 10l-8 8q-6 5-7 0-1-3 2-6l9-9q4-3 7 0t-1 7L10 20 M7 15l9-9",
    calendar: "M4 5h16v16H4z M4 10h16 M8 3v4m8-4v4",
    search: "M16 16l5 5 M3 10a7 7 0 1 0 14 0a7 7 0 1 0-14 0",
};
const icon = (name, size = 17) =>
    `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[name]}"/></svg>`;
const logo = `<svg aria-hidden="true" width="31" height="31" viewBox="0 0 32 32" fill="currentColor"><path d="M1 27L14 4h5L6 27zm9 0 5-9h6l-5 9zm8-14 3-5 10 19h-6z"/></svg>`;
const snapshot = (s = scene, b = ledger, lang = it) =>
    `?design=${b ? "b" : "a"}&scene=${s}&lang=${lang ? "it" : "en"}`;
const scenes = {
    overview: t("Overview", "Panoramica"),
    empty: t("Empty workspace", "Area vuota"),
    new: t("New Request", "Nuova richiesta"),
    offline: t("Setup blocked", "Configurazione bloccata"),
    pipeline: "Pipeline",
    list: t("Task list", "Elenco attività"),
    interrupted: t("T3 disconnected", "T3 disconnesso"),
    failed: t("Check failed", "Test fallito"),
    inbox: "Inbox",
    approval: t("Awaiting approval", "In attesa di approvazione"),
    stale: t("Candidate changed", "Candidato cambiato"),
};
const section =
    {
        empty: "overview",
        offline: "new",
        list: "pipeline",
        interrupted: "pipeline",
        failed: "pipeline",
        approval: "inbox",
        stale: "inbox",
    }[scene] || scene;
const empty = scene === "empty",
    lost = scene === "interrupted",
    failed = scene === "failed",
    offline = scene === "offline";
const approvedScreen = scene === "approval" || scene === "stale";
const expired = scene === "stale" || query.get("expired") === "1";
const stale = approvedScreen && expired;
const status = {
    active: t("Running", "In esecuzione"),
    done: t("Verified", "Verificato"),
    clock: t("Waiting", "In attesa"),
    inbox: t("Needs input", "Richiede risposta"),
    offline: t("Interrupted", "Interrotto"),
    error: t("Failed", "Fallito"),
};
// Keep the expired decision when browsing. Only the study menu starts a fresh snapshot.
const url = (destination, design, language) =>
    snapshot(destination, design, language) + (expired ? "&expired=1" : "");
const pipelineScene = section === "pipeline" ? scene : offline ? "interrupted" : "pipeline";
const tag = (s, label = status[s]) => `<span class="tag ${s}">${icon(s, 15)}${label}</span>`;
const runState = lost || offline ? "offline" : failed ? "error" : "active";
const request = t("Filter reports by date", "Filtra i report per data");
const next = t("Choose a date picker", "Scegli il selettore di date");
const decisions = [
    {
        run: "084",
        title: next,
        destination: "inbox",
        key: "front",
        label: t("Design choice", "Scelta grafica"),
        queue: "Frontend",
        scope: t("Frontend · Date filter", "Frontend · Filtro data"),
    },
    {
        run: "081",
        title: t("Review export labels", "Esamina le etichette di esportazione"),
        destination: expired ? "stale" : "approval",
        key: "approval",
        label: t("Approval", "Approvazione"),
        queue: expired ? t("Expired", "Scaduta") : t("Approval", "Approvazione"),
        scope: t("Copy update · Delivery", "Aggiornamento testi · Consegna"),
    },
];
const pending = decisions.filter((item) => item.destination !== "stale");
const count = pending.length;
const nav = [
    ["overview", t("Overview", "Panoramica")],
    ["project", t("Projects", "Progetti")],
    ["new", scenes.new],
    ["run", t("Runs", "Esecuzioni")],
    ["pipeline", "Pipeline"],
    ["inbox", "Inbox"],
    ["branch", t("Changes", "Modifiche")],
    ["agents", t("Agents", "Agenti")],
    ["providers", t("Providers", "Fornitori")],
    ["env", t("Environments", "Ambienti")],
    ["analytics", t("Analytics", "Statistiche")],
    ["settings", t("Settings", "Impostazioni")],
];
function rail() {
    return `<nav><div class="brand">${logo}<strong>Axiom</strong></div>${nav
        .map(([key, label], i) => {
            const title =
                i === 0
                    ? t("Workspace", "Area di lavoro")
                    : i === 3
                      ? t("Delivery", "Consegna")
                      : i === 7
                        ? t("Manage", "Gestione")
                        : "";
            const item = `${icon(key, 18)}<span>${label}</span>${key === "inbox" && !empty ? `<b>${count}</b>` : ""}`;
            return (
                (title ? `<small>${title}</small>` : "") +
                (scenes[key]
                    ? `<a href="${url(key === section ? scene : key)}" ${key === section ? 'aria-current="page"' : ""}>${item}</a>`
                    : `<div class="muted" title="${label}">${item}</div>`)
            );
        })
        .join("")}</nav>`;
}
function shell() {
    return `<header><div class="project">${empty ? "Axiom" : `<i class="mark">N</i> Northstar`}${icon("right", 14)}${nav.find(([id]) => id === section)[1]}</div>
    ${empty ? "" : `<a class="summary" href="${url(pipelineScene)}">R-084 ${tag(runState)}</a><a href="${url("inbox")}" class="inbox">${icon("inbox")}${count}</a>`}
    <button id="review">Mockup ${ledger ? "B" : "A"} ${icon("down", 14)}</button></header>
    <dialog aria-label="Mockup"><div class="line"><strong>Mockup</strong><form method="dialog"><button>${t("Close", "Chiudi")} · Esc</button></form></div>
    <div class="line"><a href="${url(scene, !ledger)}">${ledger ? "A · Canvas" : "B · Ledger"} ${icon("arrow")}</a><a href="${url(scene, ledger, !it)}">${it ? "English" : "Italiano"} ${icon("arrow")}</a></div>
    ${Object.entries(scenes)
        .map(([id, label]) => `<a href="${snapshot(id)}">${label}${id === scene ? icon("check") : ""}</a>`)
        .join("")}</dialog>`;
}
const heading = (title, sub, action = "") =>
    `<div class="heading"><div><h1>${title}</h1><p>${sub}</p></div>${action}</div>`;
const agents = [
    ["back", "Backend", "GPT-5"],
    ["front", "Frontend", "GPT-5"],
];
const tile = (key) => `<i class="tile ${key}">${icon(key, 20)}</i>`;
const activity = (n = 1) =>
    `<svg class="trend" width="73" height="26" viewBox="0 0 73 26" aria-hidden="true">${Array.from(
        { length: 18 },
        (_, i) => {
            const h = 4 + Math.round(17 * Math.sin((i * n) / 3) ** 4);
            return `<rect x="${4 * i}" y="${13 - h / 2}" height="${h}" width="2.5" rx="1"/>`;
        },
    ).join("")}</svg>`;
const newLink = `<a class="primary" href="${url("new")}">${icon("new")}${scenes.new}</a>`;
function overview() {
    if (empty)
        return `<div class="blank"><svg width="230" height="174" viewBox="0 0 230 174" fill="none" stroke="currentColor">
    <path d="M0 113L115 171L230 113M0 137L115 79L230 137" stroke-opacity=".4" stroke-dasharray="3 5"/>
    ${[2, 1, 0].map((i) => `<path transform="translate(0 ${i * 26})" d="M24 54L115 9L206 54V62L115 107L24 62ZM24 54L115 99L206 54M115 99V107" fill="var(--surface)" opacity="${1 - i * 0.25}"/>`).join("")}
    <path d="M86 54L115 39L144 54L115 69Z" fill="currentColor"/></svg>
    <h1>${t("Add your first project", "Aggiungi il primo progetto")}</h1><p>${t("Start with a local Git repository. You can connect T3 Code later.", "Inizia da un repository Git locale. Puoi collegare T3 Code in seguito.")}</p>
    <button class="primary" data-note="setup">${icon("new")}${t("Add project", "Aggiungi progetto")}</button></div>`;
    const runs = [
        [request, "084", "active", 2],
        [t("Restore compact tables", "Ripristina tabelle compatte"), "083", "error", 4],
        [t("Refresh invoice layout", "Aggiorna il layout delle fatture"), "082", "clock", 0],
    ];
    const deliveries = [
        [t("Localize column names", "Localizza i nomi delle colonne"), "8dc761f", "#217"],
        [t("Remove duplicate rows", "Rimuovi le righe duplicate"), "2d71a94", "#215"],
    ];
    return `${heading(t("Overview", "Panoramica"), `Northstar / reports · main`, newLink)}
    <div class="home"><section class="decisions"><h2>${t("Needs your input", "Richiede una risposta")} <em>0${count}</em></h2>
    <div class="pairs">${pending
        .map(
            ({ title, scope, destination, key, run, label }) =>
                `<a href="${url(destination)}" class="decision">${tile(key)}<div><small>R-${run} · ${label}</small><h3>${title}</h3><p>${scope}</p></div>${icon("arrow", 20)}</a>`,
        )
        .join("")}</div></section>
    <section class="runs"><h2>${t("Open runs", "Esecuzioni aperte")} <em>03</em></h2>
    <div class="panel">${runs.map(([title, no, state, n], i) => `<${i === 0 ? `a href="${url("pipeline")}"` : "div"} class="row"><code>R-${no}</code><strong>${title}</strong><span class="bars">${[0, 1, 2, 3, 4, 5].map((j) => `<i class="${j < n ? "done" : j === n ? state : ""}"></i>`).join("")}</span>${tag(state)}${i === 0 ? icon("right") : ""}</${i === 0 ? "a" : "div"}>`).join("")}</div></section>
    <section class="people"><h2>${t("Agents", "Agenti")} <em>${t("1 of 3 active", "1 su 3 attivo")}</em></h2><div class="panel">${agents.map(([key, label, model], i) => `<div class="row">${tile(key)}<div><strong>${label}</strong><p>${model} · R-084</p></div>${i ? tag("inbox") : tag("active")}</div>`).join("")}
    <div class="row">${icon("env")}T3 Code · Atlas ${tag("done", t("Online", "Connesso"))}</div></div></section>
    <section class="recent"><h2>${t("Recent deliveries", "Consegne recenti")}</h2>${deliveries.map(([label, sha, pr]) => `<div class="row"><span class="done">${icon("done", 19)}</span><strong>${label}</strong><code>${sha}</code><code>PR ${pr}</code></div>`).join("")}</section></div>`;
}
const notice = (key, headline, description) =>
    `<div class="notice ${key}">${icon(key, 20)}<div><strong>${headline}</strong><p>${description}</p></div></div>`;
const facts = (pairs) =>
    `<dl>${pairs.map(([label, value]) => `<div><dt>${label}</dt><dd>${value}</dd></div>`).join("")}</dl>`;
function compose() {
    const criteria = [
        t("Include both boundary dates.", "Includi entrambe le date limite."),
        t("Match the table, API and CSV export.", "Allinea tabella, API ed esportazione CSV."),
        t("Show an empty state for no matches.", "Mostra uno stato vuoto se non ci sono risultati."),
    ];
    return `${heading(scenes.new, `Northstar / reports · ${icon("branch", 14)}main`, `<button data-note="draft">${t("Save draft", "Salva bozza")}</button>`)}
    <div class="compose">
    <section class="editor"><h2>${t("Brief", "Descrizione")}</h2><div class="panel">
    <input aria-label="${t("Title", "Titolo")}" value="${request}">
    <textarea aria-label="${t("Brief", "Descrizione")}">${t("Let people narrow a report to a date range. Use the same filter when they download a CSV. Keep the current view when no range is set.", "Consenti di filtrare un report per intervallo di date. Applica lo stesso filtro al download del CSV. Mantieni la vista attuale se non viene impostato alcun intervallo.")}</textarea>
    <div class="row"><code>${icon("clip")} report.png</code><span>${t("1 attachment", "1 allegato")}</span></div></div>
    <h2>${t("Acceptance criteria", "Criteri di accettazione")} <em>03</em></h2>
    <div class="panel">${criteria.map((criterion, i) => `<label class="row"><code>0${i + 1}</code><textarea rows="1" aria-label="${t("Criterion", "Criterio")} ${i + 1}">${criterion}</textarea></label>`).join("")}</div></section>
    <section class="config"><h2>${t("Run settings", "Configurazione di esecuzione")}</h2>
    <div class="panel"><div class="row">${tile("pipeline")}<div><small>${t("Suggested workflow", "Flusso suggerito")}</small><h3>${t("Existing feature", "Funzionalità esistente")}</h3></div></div>
    ${facts([
        [t("Profile", "Profilo"), t("Automatic", "Automatico")],
        [t("Autonomy", "Autonomia"), t("Supervised", "Supervisionata")],
        [t("Target", "Destinazione"), "Atlas · T3 Code"],
        [t("Model", "Modello"), "GPT-5"],
        [t("Billing", "Fatturazione"), t("Subscription", "Abbonamento")],
        [t("Cost estimate", "Costo stimato"), t("Unknown", "Sconosciuto")],
        [t("Paid fallback", "Alternativa a pagamento"), t("Off", "Disabilitata")],
    ])}
    ${offline ? notice("offline", t("T3 Code offline", "T3 Code disconnesso"), t("Reconnect Atlas to plan. You can still save a draft.", "Ricollega Atlas per pianificare. Puoi salvare la bozza.")) : notice("done", t("Atlas connected", "Atlas connesso"), t("You’ll review the plan before any changes.", "Esamina il piano prima di qualsiasi modifica."))}
    <button class="primary" data-note="plan" ${offline ? "disabled" : ""}>${t("Create plan", "Crea piano")}${icon("arrow")}</button></div></section></div>`;
}
function inbox() {
    const choice = t("How should people select dates?", "Come si selezionano le date?");
    const question = approvedScreen
        ? t("Approve the export labels?", "Approvare le etichette di esportazione?")
        : choice;
    const run = approvedScreen ? "081" : "084";
    const description = approvedScreen
        ? t(
              "The copy update is ready for delivery. Approval allows one pull request. Merge stays manual.",
              "I nuovi testi sono pronti. L’approvazione consente una pull request. L’unione resta manuale.",
          )
        : t(
              "Frontend needs a layout before building the picker. Backend work can continue.",
              "Il frontend attende un layout per il selettore. Il lavoro sul backend può continuare.",
          );
    const previews = [
        [
            "01 Mar – 31 Mar",
            t("Single control", "Controllo unico"),
            t("Leaves room for other filters.", "Lascia spazio agli altri filtri."),
        ],
        ["01 Mar", "31 Mar", t("Each boundary is editable.", "Modifica le date separatamente.")],
    ];
    const choices = previews
        .map(
            ([start, end, why], i) =>
                `<label><div class="preview"><span>${icon("calendar")}${start}${i ? "" : icon("down", 14)}</span>${i ? `<span>${icon("calendar")}${end}</span>` : ""}</div><div class="option"><input type="radio" name="choice" ${i ? "" : "checked"}><strong>${i ? t("Two fields", "Due campi") : end}</strong>${i ? "" : `<em>${t("Recommended", "Consigliato")}</em>`}</div><p>${why}</p></label>`,
        )
        .join("");
    return `${heading("Inbox", expired ? t("1 pending · 1 expired", "1 in sospeso · 1 scaduta") : t("2 decisions · Northstar", "2 decisioni · Northstar"))}
    <div class="mail"><section class="queue">${decisions
        .map(
            (item) =>
                `<a href="${url(item.destination)}" ${item.run === run ? 'aria-current="page"' : ""}><small>R-${item.run} · ${item.queue}</small><h3>${item.title}</h3></a>`,
        )
        .join("")}</section>
    <section class="answer panel"><div class="line">${tag("inbox", stale ? t("Expired", "Scaduta") : status.inbox)}<code>R-${run} · ${approvedScreen ? "c8ef653" : t("Plan v2", "Piano v2")}</code></div>
    <h2>${question}</h2><p>${stale ? t("The previous decision is now read-only.", "La decisione precedente è ora di sola lettura.") : description}</p>
    ${approvedScreen ? (stale ? notice("error", t("Candidate changed", "Candidato cambiato"), t("c8ef653 → 42bf2c9. Recheck and review the new commit before approving.", "c8ef653 → 42bf2c9. Ripeti i controlli e la revisione prima di approvare.")) : notice("done", t("3 checks passed · Independent review complete", "3 controlli superati · Revisione indipendente completata"), t("Candidate c8ef653 · reports → main", "Candidato c8ef653 · reports → main"))) : `<div class="previews">${choices}</div>`}
    ${
        approvedScreen
            ? `<details>
        <summary>${t("View task", "Vedi attività")} · R-081</summary>
        <p>${t("Update CSV export labels in both languages.", "Aggiorna le etichette di esportazione CSV in entrambe le lingue.")}</p>
        <code>reports → main · c8ef653</code>
    </details>`
            : ""
    }
    <label class="reply">${t("Your answer", "La tua risposta")}<textarea ${stale ? "disabled" : ""} placeholder="${t("Add context or suggest another option…", "Aggiungi dettagli o suggerisci un’alternativa…")}"></textarea></label>
    <div class="line">${approvedScreen ? `<button data-note="answer" ${stale ? "disabled" : ""}>${t("Request changes", "Richiedi modifiche")}</button>` : `<a href="${url("pipeline")}">${icon("pipeline")}${t("View task", "Vedi attività")}</a>`}<button class="primary" data-note="answer" ${stale ? "disabled" : ""}>${approvedScreen ? t("Approve PR creation", "Approva la creazione della PR") : t("Send answer", "Invia risposta")}${icon("arrow")}</button></div></section></div>`;
}
const tasks = [
    [
        "brief",
        t("Brief", "Richiesta"),
        "done",
        t("Analyst", "Analista"),
        "",
        t("Criteria captured", "Criteri registrati"),
        "brief.md",
    ],
    [
        "plan",
        t("Plan", "Piano"),
        "done",
        t("Architect", "Architetto"),
        "01",
        t("Contract agreed", "Contratto definito"),
        "schema.json",
    ],
    [
        "front",
        "Frontend",
        failed ? "done" : lost ? "offline" : "inbox",
        t("Frontend Developer", "Sviluppatore frontend"),
        "02",
        failed
            ? t("Picker complete", "Selettore pronto")
            : lost
              ? t("Outcome unknown", "Esito sconosciuto")
              : next,
        "DateFilter.tsx",
    ],
    [
        "back",
        "Backend",
        failed ? "done" : lost ? "offline" : "active",
        t("Backend Developer", "Sviluppatore backend"),
        "02",
        failed
            ? t("API complete", "API completata")
            : lost
              ? t("Outcome unknown", "Esito sconosciuto")
              : t("Testing date ranges", "Verifica intervalli"),
        "reports.rs",
    ],
    [
        "verify",
        t("Verification", "Verifica"),
        failed ? "error" : "clock",
        t("QA Engineer", "Tecnico QA"),
        "03 + 04",
        failed ? t("CSV mismatch", "CSV incoerente") : t("Join both worktrees", "Integra i due rami"),
        "range.spec.ts",
    ],
    [
        "approval",
        t("Approval", "Approvazione"),
        "clock",
        t("Project owner", "Titolare progetto"),
        "05",
        t("Review candidate", "Esamina candidato"),
        "—",
    ],
];
let selected = failed ? 4 : 2;
function inspector() {
    const [key, name, state, role, needs, progress, file] = tasks[selected];
    const waiting = state === "clock",
        blocked = state === "offline";
    const log = waiting
        ? t("Waiting for", "In attesa di") + " " + needs
        : blocked
          ? t("Last seen · Atlas", "Ultimo contatto · Atlas")
          : state === "error"
            ? "CSV 16 ≠ API 17"
            : progress;
    const evidence = waiting
        ? "—"
        : state === "error"
          ? "range.spec.ts · c791b1e"
          : state === "done"
            ? t("Checks passed", "Test superati")
            : t("Pending", "In attesa");
    return `<div class="identity"><small>${t("Task", "Attività")} / 0${selected + 1}</small><h2>${tile(key)}${name}</h2>${tag(state)}<p>${progress}</p>${state === "inbox" ? `<a class="primary" href="${url("inbox")}">${t("Review decision", "Esamina decisione")}${icon("arrow")}</a>` : ""}</div>
    ${facts([
        [t("Agent", "Agente"), selected === 5 ? "—" : role],
        [t("Model", "Modello"), selected === 5 ? "—" : "GPT-5"],
        [t("Target", "Destinazione"), "Atlas · T3 Code"],
        [t("Depends on", "Dipende da"), needs || "—"],
    ])}
    <div class="detail"><small>${t("Changes", "Modifiche")}</small><code>${waiting ? "—" : file}</code>
    <small>${t("Evidence", "Evidenze")}</small><p>${evidence}</p><small>Log</small><code>14:08 · ${log}</code></div>`;
}
function graph() {
    const coords = ledger
        ? [
              [0, 78],
              [226, 78],
              [452, 0],
              [452, 156],
              [678, 78],
              [904, 78],
          ]
        : [
              [135, 0],
              [135, 118],
              [0, 236],
              [270, 236],
              [135, 354],
              [135, 472],
          ];
    const [w, h] = ledger ? [1084, 250] : [486, 560];
    const nodes = tasks
        .map(
            ([key, name, state, role, needs], i) =>
                `<button data-index="${i}" aria-label="0${i + 1} · ${name} · ${status[state]} · ${t("Depends on", "Dipende da")} ${needs || "—"}" style="left:${coords[i][0]}px;top:${coords[i][1]}px" aria-pressed="${selected === i}"><strong>${icon(key, 18)}${name}</strong><code>0${i + 1}</code>${tag(state)}<span class="dependency">${t("After", "Dopo")} ${needs || "—"}</span></button>`,
        )
        .join("");
    const lines = ledger
        ? [
              "M180 125H226",
              "M406 125C435 125 423 47 452 47",
              "M406 125C435 125 423 203 452 203",
              "M632 47C661 47 649 125 678 125",
              "M632 203C661 203 649 125 678 125",
              "M858 125H904",
          ]
        : [
              "M243 88V118",
              "M243 206C243 225 108 217 108 236",
              "M243 206C243 225 378 217 378 236",
              "M108 324C108 343 243 335 243 354",
              "M378 324C378 343 243 335 243 354",
              "M243 442V472",
          ];
    return `<div id="frame"><div id="diagram" role="group" aria-label="${t("Tasks in dependency order", "Attività in ordine di dipendenza")}" style="--width:${w}px;--height:${h}px"><svg aria-hidden="true" width="${w}" height="${h}">${lines.map((d, i) => `<path d="${d}" fill="none" stroke-width="2" stroke="${i < 3 ? "var(--green)" : "var(--line2)"}" stroke-dasharray="${i >= 3 ? "5 3" : "none"}"/>`).join("")}
    <circle cx="${ledger ? 406 : 243}" cy="${ledger ? 125 : 206}" r="4" fill="var(--green)"/>
    <circle cx="${ledger ? 678 : 243}" cy="${ledger ? 125 : 354}" r="4" fill="var(--line2)"/>
    </svg>${nodes}</div></div>`;
}
function pipeline() {
    const problem = lost
        ? notice(
              "offline",
              t("Atlas disconnected · Completion unknown", "Atlas disconnesso · Esito sconosciuto"),
              t(
                  "Wait for T3 Code to reconnect. Inspect original threads T-31 and T-32 before resuming.",
                  "Attendi la riconnessione di T3 Code. Controlla i thread originali T-31 e T-32 prima di riprendere.",
              ),
          )
        : failed
          ? notice(
                "error",
                t("CSV excludes the last day", "Il CSV esclude l’ultimo giorno"),
                t(
                    "Delivery blocked at c791b1e. Inspect the failed check before repair.",
                    "Consegna bloccata su c791b1e. Esamina il test fallito prima della correzione.",
                ),
            )
          : "";
    return `${heading(request, `<code>R-084</code> · ${t("Plan v2", "Piano v2")} ${tag(runState)}`, `<div class="actions"><button data-note="pause" ${lost || failed ? "disabled" : ""}>${icon("pause", 14)}${t("Pause", "Pausa")}</button><button data-note="stop" ${lost ? "disabled" : ""}>${icon("stop", 14)}${t("Cancel", "Annulla")}</button></div>`)}
    ${problem}<div class="flow">
    <section class="work panel"><div class="toolbar"><div class="switch"><button id="graph">${icon("pipeline")}${t("Graph", "Grafo")}</button><button id="list">${icon("list")}${t("List", "Elenco")}</button></div>
    <div class="online">${lost || failed ? tag(runState) : `${activity(2)} Backend · ${status.active}`}</div>
    <div class="zoom"><button id="out" aria-label="${t("Zoom out", "Riduci")}">${icon("minus")}</button><code id="level"></code><button id="in" aria-label="${t("Zoom in", "Ingrandisci")}">${icon("new")}</button><button id="fit" aria-label="${t("Fit", "Adatta")}">${icon("fit")}</button></div></div>
    <div id="stage">${graph()}</div>
    <footer><span>${icon("branch")}reports / main</span><code>${failed ? "c791b1e" : "base 6ff04ca"}</code><code>${icon("clock", 15)}00:12:41</code></footer></section>
    <aside aria-live="polite" class="panel">${inspector()}</aside></div>`;
}
const screens = { overview, new: compose, pipeline, inbox };
document.body.innerHTML = `${rail()}<div class="workspace">${shell()}<main class="screen-${section}">${screens[section]()}<output></output></main></div>`;
const $ = (q) => document.querySelector(q);
$("#review").onclick = () => $("dialog").showModal();
document.addEventListener("keydown", (event) => {
    if ((event.ctrlKey || event.metaKey) && event.key === "k") {
        event.preventDefault();
        $("dialog").showModal();
    }
});
const notes = {
    pause: t(
        "Pause stops new tasks. Running work continues.",
        "La pausa blocca nuove attività. Il lavoro in corso continua.",
    ),
    stop: t(
        "Cancellation requests a stop and preserves changes.",
        "L’annullamento richiede l’arresto e conserva le modifiche.",
    ),
    answer: t("No answer was submitted.", "Nessuna risposta inviata."),
    plan: t("No agent was started.", "Nessun agente avviato."),
    draft: t(
        "Edits last until you leave this screen.",
        "Le modifiche durano fino all’uscita da questa schermata.",
    ),
    setup: t("No folder was opened.", "Nessuna cartella aperta."),
};
document.querySelectorAll("[data-note]").forEach(
    (button) =>
        (button.onclick = () => {
            $("output").textContent = "Mockup · " + notes[button.dataset.note];
        }),
);
if (section === "pipeline") {
    const stage = $("#stage"),
        diagram = $("#diagram"),
        frame = $("#frame");
    const nodes = Array.from(diagram.querySelectorAll("button"));
    let zoom = 1;
    function resize() {
        if (stage.classList.contains("listing")) return;
        const scale = Math.min(1, (stage.clientWidth - 34) / diagram.offsetWidth) * zoom;
        diagram.style.transform = `scale(${scale})`;
        frame.style.width = diagram.offsetWidth * scale + "px";
        frame.style.height = diagram.offsetHeight * scale + "px";
        $("#level").textContent = Math.round(scale * 100) + "%";
    }
    function mode(list) {
        stage.classList.toggle("listing", list);
        $("#graph").setAttribute("aria-pressed", !list);
        $("#list").setAttribute("aria-pressed", list);
        $(".zoom").hidden = list;
        resize();
    }
    nodes.forEach((node, i) => {
        node.onclick = () => {
            selected = i;
            nodes.forEach((button, j) => button.setAttribute("aria-pressed", i === j));
            $("aside").innerHTML = inspector();
        };
        node.onkeydown = (e) => {
            const next = {
                ArrowDown: i + 1,
                ArrowRight: i + 1,
                ArrowUp: i - 1,
                ArrowLeft: i - 1,
                Home: 0,
                End: 5,
            }[e.key];
            if (nodes[next]) {
                e.preventDefault();
                nodes[next].focus();
                nodes[next].click();
            }
        };
    });
    $("#in").onclick = () => {
        zoom = Math.min(5, zoom + 0.25);
        resize();
    };
    $("#out").onclick = () => {
        zoom = Math.max(0.5, zoom - 0.25);
        resize();
    };
    $("#fit").onclick = () => {
        zoom = 1;
        resize();
    };
    $("#graph").onclick = () => mode(false);
    $("#list").onclick = () => mode(true);
    mode(scene === "list" || matchMedia(ledger ? "(max-width: 950px)" : "(max-width: 760px)").matches);
    window.addEventListener("resize", resize);
}
