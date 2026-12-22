let result;
try {
const shell = document.querySelector("main");
const heading = shell?.querySelector("h1");
const languageButton = shell?.querySelector("#language");
const initialLanguage = shell?.lang;
if (!heading || !languageButton || !["en", "it"].includes(initialLanguage)) {
    throw new Error("Unlocalized empty workspace or missing language control");
}

// A background WebView can coalesce each short timer into a long wait.
// Observe only while waiting. The Python harness owns the wall-clock limit.
async function until(read, timeoutMessage, timeout = 3000) {
    const current = read();
    if (current) return current;
    let observer, timer;
    try {
        return await new Promise((resolve, reject) => {
            observer = new MutationObserver(() => {
                try {
                    const value = read();
                    if (value) resolve(value);
                } catch (cause) {
                    reject(cause);
                }
            });
            observer.observe(document.documentElement, {
                attributes: true, childList: true, characterData: true, subtree: true
            });
            timer = setTimeout(() => reject(new Error(timeoutMessage())), timeout);
        });
    } finally {
        observer?.disconnect();
        clearTimeout(timer);
    }
}

function verifyMetadata(language) {
    return until(
        () => shell.lang === language && document.documentElement.lang === language && document.title === "Axiom",
        () => `Expected Axiom in ${language}. Got ${document.title}, html=${document.documentElement.lang}, main=${shell.lang}`,
        2000
    );
}

function verifySetup(language) {
    const expected = language === "it" ? "riavvia Axiom" : "restart Axiom";
    return until(() => {
        const setup = shell.querySelector("#t3-setup");
        return setup?.textContent.includes(expected) && setup.textContent.includes("AXIOM_T3_PATH")
            && setup.getBoundingClientRect().height > 0;
    }, () => "Missing localized T3 setup guidance");
}

function waitFor(selector) {
    return until(() => shell.querySelector(selector), () => `Missing desktop element ${selector}`);
}

const verificationCheckout = await dioxus.recv();
dioxus.send("workspace " + document.visibilityState);
await verifyMetadata(initialLanguage);
await verifySetup(initialLanguage);
const { width, height } = heading.getBoundingClientRect();
const style = getComputedStyle(heading);
if (width <= 0 || height <= 0 || style.visibility !== "visible") {
    throw new Error(`Empty workspace heading lacks visible layout (${width}x${height})`);
}

async function verifyDiagnostics(language) {
    await verifySetup(language);
    const italian = language === "it";
    const guide = await waitFor("#setup-guide > summary");
    guide.focus();
    if (document.activeElement !== guide || !guide.textContent.includes(italian ? "Collega" : "Connect")) {
        throw new Error("Setup guide is not localized or focusable");
    }
    guide.click();
    const save = await waitFor("#setup-save:enabled");
    save.focus();
    const platform = shell.querySelector("#setup-platform").textContent;
    if (document.activeElement !== save
        || !save.textContent.includes(italian ? "Crea profilo privato" : "Create private profile")
        || !shell.querySelector("#setup-home")?.value
        || !shell.querySelector("#setup-t3") || !shell.querySelector("#setup-codex")
        || !shell.querySelector("#setup-version-codex")?.textContent
        || (!/linux/i.test(platform) && !shell.querySelector("#setup-requirements")?.textContent)) {
        throw new Error("Missing private profile, keyboard access or native worker prerequisites");
    }
    guide.click();
    const gates = [...shell.querySelectorAll("#setup-gates dd")].map(node => node.textContent);
    if (!shell.querySelector("#setup-platform")?.textContent.includes("Axiom ")
        || !shell.querySelector("#setup-engine")?.textContent
        || !shell.querySelector("#setup-git")?.textContent
        || !shell.querySelector("#setup-provider")?.textContent.includes(italian ? "Non verificata" : "Unverified")
        || gates.length !== 5 || gates.slice(0, 4).some(value => value !== (italian ? "Bloccato" : "Blocked"))
        || !gates[4].includes("T3") || shell.querySelector("#setup-start")
        || shell.querySelector("#setup").scrollWidth > shell.querySelector("#setup").clientWidth + 1) {
        throw new Error("Offline diagnostics granted access, overflowed or lost local information");
    }
}
await verifyDiagnostics(initialLanguage);
const retry = await waitFor("#setup-recheck:enabled");
retry.focus();
if (document.activeElement !== retry) throw new Error("Cannot focus diagnostic retry");
retry.click();
await waitFor("#setup-recheck:disabled");
await waitFor("#setup-recheck:enabled");
await verifySetup(initialLanguage);
await waitFor("#setup-project:enabled");

const nextLanguage = initialLanguage === "en" ? "it" : "en";
languageButton.click();
await verifyMetadata(nextLanguage);
await verifyDiagnostics(nextLanguage);
(await waitFor("#settings:enabled")).click();
const diagnostics = await waitFor("#setup-details > summary");
diagnostics.focus();
if (document.activeElement !== diagnostics) throw new Error("Cannot focus Settings diagnostics");
diagnostics.click();
await waitFor("#setup-details[open]");
await verifyDiagnostics(nextLanguage);

// Exercise the real implementation form after offline recovery. A complete
// draft still cannot start a task when the CLI is missing.
dioxus.send("implementation");
(await waitFor("#implementation:enabled")).click();
await waitFor("#implementation-heading");
const repositoryPath = navigator.userAgent.includes("Windows") ? "C:\\Axiom Smoke\\fixture" : "/tmp/axiom-smoke-fixture";
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    await verifySetup(language);
    for (const [id, value] of [
        ["repository", repositoryPath],
        ["brief", "Add a date filter"],
        ["criteria", "Respect both boundaries"],
        ["command", "test"],
    ]) {
        const input = await waitFor(`#implementation-${id}:enabled`);
        input.value = value;
        input.dispatchEvent(new Event("input", { bubbles: true }));
    }
    const heading = shell.querySelector("#implementation-heading");
    const start = shell.querySelector("#implementation-start");
    const expected = language === "it" ? ["Implementazione", "Avvia implementazione"] : ["Implementation", "Start implementation"];
    const billing = language === "it" ? "Fatturazione non verificata" : "Billing unverified";
    const checkout = language === "it" ? "copia locale pulita" : "clean local copy";
    if (heading.textContent.trim() !== expected[0]
        || start?.textContent.trim() !== expected[1]
        || !start.disabled
        || !shell.querySelector("#implementation-billing")?.textContent.includes(billing)
        || !shell.querySelector("#implementation-command-help")?.textContent.includes(checkout)
        || shell.querySelector("#send, #start, #implementation-verify, #delivery-publish, #delivery-reconcile")) {
        throw new Error("Missing CLI did not leave the localized implementation form unavailable");
    }
}

// The project catalog is available without a provider. Preserve input and
// localized actions across a language switch, including the confirmation step.
dioxus.send("projects");
(await waitFor("#projects:enabled")).click();
const input = await waitFor("#catalog-name:enabled");
input.value = "Città di prova";
input.dispatchEvent(new Event("input", { bubbles: true }));
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const save = await waitFor("#catalog-save:enabled");
    if (save.textContent.trim() !== (language === "it" ? "Salva" : "Save")
        || shell.querySelector("#catalog-name").value !== "Città di prova") {
        throw new Error("Missing catalog translation or project draft");
    }
}
(await waitFor("#catalog-save:enabled")).click();
// Save an idea before registering a repository. A language switch and loss
// of focus preserve the text. An offline planning grant stays unavailable.
dioxus.send("new software");
(await waitFor("#project-product:enabled")).click();
const idea = await waitFor("#product-idea:enabled");
idea.focus();
idea.value = "Città · Map accessible public spaces";
idea.dispatchEvent(new Event("input", { bubbles: true }));
await waitFor("#save-brief:enabled");
idea.blur();
for (const language of [nextLanguage, initialLanguage]) {
    languageButton.click();
    await verifyMetadata(language);
    if ((await waitFor("#product-idea:enabled")).value !== idea.value ||
        (await waitFor("#save-brief:enabled")).textContent.trim() !==
            (language === "it" ? "Salva requisiti" : "Save brief") ||
        !shell.querySelector("#generate-product:disabled")) {
        throw new Error("Offline product draft or locale lost");
    }
}
(await waitFor("#product-visual:enabled")).click();
// Exercise a change and a save in the same event batch.
(await waitFor("#save-brief:enabled")).click();
await until(() => shell.querySelector(".product-state")?.textContent.includes("v1"),
    () => "Brief was not recorded offline");
(await waitFor("#projects:enabled")).click();
await waitFor("#project-product:enabled");
(await waitFor("#product:enabled")).click();
if ((await waitFor("#product-idea:enabled")).value !== idea.value) {
    throw new Error("Saved brief was not restored");
}
// A manually written roadmap and a visual decision require no agent turn.
// Keep the command inert. This probe grants no build or repository access.
dioxus.send("design");
(await waitFor("[data-product-page=Roadmap]:enabled")).click();
(await waitFor("#manual-roadmap:enabled")).click();
await waitFor("#save-roadmap:disabled");
const planFields = shell.querySelectorAll(".product-grid > :first-child textarea");
const planValues = [idea.value, "Offline", "Static site", "Portable", "Server", "No sync",
    "Local data", "Cloud", "Open entry", "Entry is readable", "Missing data", "Open index.html", "",
    "map", "M1", "Show accessible parks", "Read a park entry", "A park is visible", "", ".", "test"];
if (planFields.length !== planValues.length) throw new Error("Missing roadmap fields");
planFields.forEach((field, i) => {
    field.value = planValues[i];
    field.dispatchEvent(new Event("input", { bubbles: true }));
});
(await waitFor("#save-roadmap:enabled")).click();
await waitFor("#approve-roadmap:disabled");
await waitFor("#inbox .badge");
(await waitFor("#inbox:enabled")).click();
(await waitFor(".inbox .product-decision .explore-design:enabled")).click();
for (const name of ["workspace", "board", "focus"]) {
    if (!(await waitFor(".concept.mock-" + name)).textContent.includes("Show accessible parks")) {
        throw new Error("Concept is missing the product journey");
    }
}
(await waitFor(".concept-card .enlarge:enabled")).click();
(await waitFor(".enlarged .enlarge:enabled")).click();
await waitFor(".concept-card:nth-child(3)");
await enter(".concept-card textarea", "Keep keyboard navigation");
(await waitFor(".concept-card .annotate:enabled")).click();
await waitFor('.inbox .product-decision[data-revision="4"]');
(await waitFor(".concept-card .vary:enabled")).click();
(await waitFor(".concept-card:nth-child(4) .choose:enabled")).click();
await until(() => !shell.querySelector(".inbox .product-decision") && shell.querySelector(".inbox-heading h1")?.textContent.endsWith("· 0"),
    () => "Chosen visual decision is still pending");
(await waitFor("#product:enabled")).click();
await waitFor(".product-side .concept");
(await waitFor("#approve-roadmap:enabled")).click();
await until(() => shell.querySelector(".product-state")?.textContent.includes("v7"),
    () => "Could not approve the visual roadmap");
await enter("#product-folder", repositoryPath);
await waitFor("#build-product:disabled");
if (!shell.querySelector("#product-authorize:disabled") || !shell.querySelector(".product-side .concept")) {
    throw new Error("Offline build must preserve design and withhold execution");
}
(await waitFor("[data-product-page=History]:enabled")).click();
const revisions = await waitFor(".product-stack select");
revisions.value = "1";
revisions.dispatchEvent(new Event("change", {bubbles:true}));
await until(() => shell.querySelector(".product-comparison h2")?.textContent.startsWith("v1 ·"),
    () => "Selected historical brief was not restored");
(await waitFor("#projects:enabled")).click();
(await waitFor("#project-history:enabled")).click();
const statusFilter = await waitFor("#history-status:enabled");
statusFilter.value = "1";
statusFilter.dispatchEvent(new Event("change", { bubbles: true }));
(await waitFor("#history-save:enabled")).click();
await waitFor(".history-list [role=status] small:not(.notice)");
await waitFor("#history-save:enabled");
(await waitFor("#project-back")).click();
(await waitFor("#project-history:enabled")).click();
if ((await waitFor("#history-status:enabled")).value !== "1") {
    throw new Error("Saved filter was not restored");
}
(await waitFor("#project-back")).click();
(await waitFor("#project-settings:enabled")).click();
(await waitFor('#pause-engine[aria-pressed="false"]:enabled')).click();
(await waitFor('#pause-engine[aria-pressed="true"]:enabled')).click();
await waitFor('#pause-engine[aria-pressed="false"]:enabled');
await waitFor("#settings-ProjectAgents:enabled");
await waitFor("#setup-details > summary");
const agents = () => shell.querySelector("#settings-ProjectAgents");
const defaults = {
    GlobalAgents: 5, ProjectAgents: 3, RepairCycles: 3, Attempts: 2, Depth: 2,
    IndependentReview: true, CosmeticFixes: false, AutomaticMerge: false,
    ConfirmEveryPlan: false, RetainFailed: true, WaitForQuota: true, RequireTokenAccounting: false,
};
async function effectiveSetting(name, expected) {
    const field = typeof expected === "boolean" ? "flag" : "limit";
    return waitFor(`.settings-preview [data-${field}="${name}"][data-effective="${expected}"]`);
}
async function checkDefaults() {
    for (const [name, value] of Object.entries(defaults)) {
        const node = await effectiveSetting(name, value);
        const source = shell.lang === "it" ? "Predefinito" : "Built-in";
        if (!node.textContent.includes(source)) throw new Error(`Wrong default source for ${name}`);
    }
}
async function saveLayer() {
    const revision = (await waitFor("#settings-revision")).textContent;
    (await waitFor("#settings-save:enabled")).click();
    await until(() => shell.querySelector("#settings-revision")?.textContent !== revision
        && shell.querySelector("#scope-User:enabled"), () => "No new saved settings revision");
}
async function chooseFlag(name, value) {
    const input = await waitFor(`#settings-${name}:enabled`);
    input.value = value ? "1" : "0";
    input.dispatchEvent(new Event("change", { bubbles: true }));
}
await checkDefaults();
const startCap = await waitFor("#settings-AiStarts:enabled");
startCap.focus();
if (document.activeElement !== startCap) throw new Error("Cannot focus AI limits");
await enter("#settings-AiStarts", "65535");
await waitFor("#settings-AiStarts[aria-invalid=true]");
await enter("#settings-AiStarts", "4");
await effectiveSetting("AiStarts", 4);
await chooseFlag("RequireTokenAccounting", true);
await waitFor("#ai-accounting-stop");
for (const value of ["65536", "0"]) {
    await enter("#settings-ProjectAgents", value);
    await waitFor(".settings-preview [role=alert]");
    await waitFor("#settings-ProjectAgents[aria-invalid=true]");
    if (!shell.querySelector("#settings-save").disabled) throw new Error("Invalid concurrency can be saved");
    await enter("#settings-ProjectAgents", "3");
    await effectiveSetting("ProjectAgents", 3);
}
await enter("#settings-ProjectAgents", "7");
await waitFor('[data-cap="ProjectAgents"]');
await effectiveSetting("ProjectAgents", 5);
await chooseFlag("AutomaticMerge", true);
await effectiveSetting("AutomaticMerge", true);
await saveLayer();
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const expected = language === "it" ? "Concorrenza globale" : "Global concurrency";
    if (!shell.querySelector(".effective").textContent.includes(expected)) {
        throw new Error("The projected global ceiling lacks a translated source");
    }
}
for (const scope of ["Project", "User", "NextRun", "Ceilings"]) {
    (await waitFor(`#scope-${scope}:enabled`)).click();
    await waitFor(`#scope-${scope}[aria-pressed=true]`);
    if (scope !== "Project") {
        await enter("#settings-AiStarts", "3");
        await effectiveSetting("AiStarts", 3);
        await enter("#settings-RepairStarts", "1");
        await effectiveSetting("RepairStarts", 1);
        await enter("#settings-Attempts", "0");
        await enter("#settings-RepairCycles", "0");
        await waitFor("#zero-attempts");
        await waitFor("#zero-repairs");
        if (scope !== "Ceilings") {
            await chooseFlag("IndependentReview", false);
            await chooseFlag("CosmeticFixes", true);
            await chooseFlag("AutomaticMerge", true);
            await effectiveSetting("IndependentReview", false);
            await effectiveSetting("CosmeticFixes", true);
            await effectiveSetting("AutomaticMerge", false);
        }
        await saveLayer();
    }
    const reset = await waitFor("#settings-reset:enabled");
    reset.focus();
    if (document.activeElement !== reset) throw new Error("Settings reset cannot receive focus");
    reset.click();
    await checkDefaults();
    await saveLayer();
    if (agents().value || Array.from(shell.querySelectorAll(".settings-editor select")).some(item => item.value)) {
        throw new Error(`Reset left a stale override in ${scope}`);
    }
}
async function settingsScope(scope) {
    (await waitFor(`#scope-${scope}:enabled`)).click();
    await waitFor(`#scope-${scope}[aria-pressed=true]`);
}
await settingsScope("User");
await enter("#settings-ProjectAgents", "2");
await chooseFlag("IndependentReview", false);
await saveLayer();
await settingsScope("NextRun");
await chooseFlag("IndependentReview", true);
await enter("#settings-ProjectAgents", "1");
await enter("#settings-Attempts", "2");
await enter("#settings-RepairCycles", "3");
await saveLayer();
await settingsScope("Project");
await waitFor('#settings-IndependentReview option[data-inherited="false"]');
await effectiveSetting("IndependentReview", true);
await enter("#settings-ProjectAgents", "3");
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const inherited = await waitFor('[data-inherited-limit="ProjectAgents"]');
    const expected = language === "it" ? "Ereditato · 2 (Utente)" : "Inherited · 2 (User)";
    if (!inherited.textContent.includes(expected) || agents().value !== "3") {
        throw new Error("A project override hid the inherited user limit");
    }
    await effectiveSetting("ProjectAgents", 1);
}
await enter("#settings-ProjectAgents", "8");
await waitFor('[data-scope-cap="ProjectAgents"]');
await effectiveSetting("ProjectAgents", 1);
await enter("#settings-Attempts", "0");
await enter("#settings-RepairCycles", "0");
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const attempts = await waitFor('[data-scope-zero="Attempts"]');
    const repairs = await waitFor('[data-scope-zero="RepairCycles"]');
    if (!attempts.textContent.includes(language === "it" ? "Progetto · Nessun" : "Project · No automatic")
        || !repairs.textContent.includes(language === "it" ? "Progetto · I cicli" : "Project · Automatic repair")) {
        throw new Error("A one-off override hid the project’s zero budgets");
    }
    await effectiveSetting("Attempts", 2);
    await effectiveSetting("RepairCycles", 3);
}
(await waitFor("#settings-reset:enabled")).click();
for (const scope of ["NextRun", "User"]) {
    await settingsScope(scope);
    (await waitFor("#settings-reset:enabled")).click();
    await saveLayer();
}
(await waitFor("#project-back")).click();
(await waitFor("#project-settings:enabled")).click();
await checkDefaults();
(await waitFor("#project-back")).click();
(await waitFor("#catalog-archive:enabled")).click();
(await waitFor("#catalog-restore:enabled")).click();
for (const name of ["alpha", "beta"]) {
    (await waitFor("#catalog-attach:enabled")).click();
    const linked = await waitFor("#catalog-linked:enabled");
    if (linked.checked || shell.querySelector("#catalog-checks").value || shell.querySelector("#catalog-location").value) {
        throw new Error("Old repository draft was reused");
    }
    linked.click();
    const ref = await waitFor("#catalog-location[data-linked=true]");
    ref.value = "fixture/" + name;
    ref.dispatchEvent(new Event("input", { bubbles: true }));
    const checks = shell.querySelector("#catalog-checks");
    checks.value = "test " + name;
    checks.dispatchEvent(new Event("input", { bubbles: true }));
    (await waitFor("#catalog-save:enabled")).click();
    await waitFor("#catalog-name:enabled");
}
if (Array.from(shell.querySelectorAll(".catalog-repo code")).map(e => e.textContent).join(",") !== "test alpha,test beta") {
    throw new Error("Repository commands did not remain separate");
}
if (verificationCheckout) {
    dioxus.send("verification onboarding");
    (await waitFor("#catalog-attach:enabled")).click();
    const location = await waitFor("#catalog-location:enabled");
    location.focus();
    location.value = verificationCheckout;
    location.dispatchEvent(new Event("input", { bubbles: true }));
    await waitFor("#verification-discover:enabled");
    // A real focus change starts discovery without pressing Analyze.
    (await waitFor("#catalog-base:enabled")).focus();
    await waitFor(".verification-command");
    await waitFor("#verification-consent:enabled");
    if (!shell.querySelector("#catalog-save").disabled
        || ![...shell.querySelectorAll(".verification-command")].some(command => command.textContent.startsWith("cargo "))) {
        throw new Error("Missing command preview or consent boundary");
    }
    for (const language of [nextLanguage, initialLanguage]) {
        if (language !== shell.lang) languageButton.click();
        await verifyMetadata(language);
        const consent = await waitFor("#verification-consent:enabled");
        consent.focus();
        const title = shell.querySelector(".verification-profile h3").textContent;
        if (consent.checked || document.activeElement !== consent
            || title !== (language === "it" ? "Profilo di verifica" : "Verification profile")) {
            throw new Error("Verification preview lost localization, focus or fresh consent");
        }
        dioxus.send("verification preview " + language);
    }
    (await waitFor("#verification-consent:enabled")).click();
    (await waitFor("#catalog-save:enabled")).click();
    const entries = await until(() => {
        const list = [...shell.querySelectorAll(".catalog-repo")];
        return list.length === 3 && list;
    }, () => "Approved local registration was not saved");
    entries.at(-1).click();
    await waitFor(".verification-check input:checked");
    if (shell.querySelector("#verification-consent") || !shell.querySelector(".verification-command")) {
        throw new Error("Saved approval did not reopen with the original commands");
    }
    (await waitFor("#catalog-back:enabled")).click();
    await waitFor("#catalog-name:enabled");
}
(await waitFor("#catalog-remove:enabled")).click();
(await waitFor("#catalog-confirm:enabled")).click();
await waitFor("#catalog-new[aria-pressed=true]:enabled");
if (shell.querySelectorAll('[data-recover="41000000-0000-4000-8000-000000000001"]').length !== 1) {
    throw new Error("Unassigned runs must share a single project recovery action");
}

// Only the visible question owns the draft. Changing language keeps it,
// while switching questions must detach both the text and the submit action.
dioxus.send("inbox");
(await waitFor("#inbox:enabled")).click();
const recovery = '[data-recovery-run="43000000-0000-4000-8000-000000000031"]';
const recoveryAction = await waitFor(recovery + " .inbox-footer button:enabled");
recoveryAction.focus();
if (document.activeElement !== recoveryAction) throw new Error("Recovery action cannot receive focus");
recoveryAction.click();
await until(() => (shell.querySelector(recovery + " [role=status]")?.textContent || "")
    .includes(initialLanguage === "it" ? "Controllo dello stato terminato" : "Status check finished"),
    () => "Original recovery status could not be checked");
if (shell.querySelectorAll("[data-recovery-run]").length !== 2) {
    throw new Error("Recovery status check duplicated a notice");
}
const answer = await waitFor("#decision-answer:enabled");
answer.value = "Only for question one";
answer.dispatchEvent(new Event("input", { bubbles: true }));
await waitFor("#save-answer:enabled");
languageButton.click();
await verifyMetadata(nextLanguage);
if (!(await waitFor(recovery + " .inbox-footer button:enabled")).textContent.includes(
    nextLanguage === "it" ? "Controlla lo stato originale" : "Check original status"
)) {
    throw new Error("Recovery action did not change language");
}
if ((await waitFor("#decision-answer")).value !== answer.value) {
    throw new Error("Language switch cleared the pending answer");
}
const opener = await waitFor("#inbox-original");
opener.focus();
opener.click();
const original = await waitFor("#inbox-source[open]");
if (!original.textContent.includes("Outer spaces disappear")) {
    throw new Error("Missing original acceptance criteria");
}
(await waitFor("#inbox-back")).click();
await waitFor("#inbox-source:not([open])");
if (document.activeElement !== opener || answer.value !== "Only for question one") {
    throw new Error("Returning from the request lost focus or the draft");
}
(await waitFor(".inbox-item:nth-child(2)")).click();
await waitFor('.inbox-item:nth-child(2)[aria-pressed="true"]');
const secondAnswer = await waitFor("#decision-answer:enabled");
if (secondAnswer.value !== "" || !shell.querySelector("#save-answer").disabled) {
    throw new Error("The new question inherited a previous answer");
}
secondAnswer.value = "Only for question two";
secondAnswer.dispatchEvent(new Event("input", { bubbles: true }));
(await waitFor("#save-answer:enabled")).click();
await waitFor(".inbox-saved");
await waitFor("#decision-answer:enabled");
if (shell.querySelectorAll(".inbox-item").length !== 1 ||
    !shell.querySelector(".inbox-detail h2").textContent.includes("Question 1?") ||
    !shell.querySelector("#save-answer").disabled) {
    throw new Error("An answer affected an unrelated question");
}

// Linked mode stays selected on failure and exposes no local action.
dioxus.send("linked");
(await waitFor("#linked:enabled")).click();
(await waitFor("#check-links")).click();
await waitFor(".links .notice");
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const expected = language === "it" ? "Percorso CLI non valido" : "Invalid CLI path";
    if (shell.querySelector("#start, #send, #inspect, #implementation-start, #delivery-publish, #delivery-reconcile, .link")
        || !shell.querySelector(".links .notice")?.textContent.includes(expected)) {
        throw new Error("Missing CLI did not leave the linked view unavailable");
    }
}
// Exercise native WebView remounting with different project identities,
// two open runs, overlapping task IDs and separate linked draft selections.
function projectId(index) {
    return "41000000-0000-4000-8000-00000000000" + index;
}
async function enter(selector, text) {
    const field = await waitFor(selector + ":enabled");
    field.value = text;
    field.dispatchEvent(new Event("input", { bubbles: true }));
}
async function enterDraft(selector, text) {
    await enter(selector, text);
    // Setting .value only edits the WebView. Dioxus writes initial_value
    // back to defaultValue once the project's draft has received the input.
    await until(
        () => shell.querySelector(selector)?.defaultValue === text,
        () => `Unconfirmed project draft field ${selector}`
    );
}
async function switchTo(index, view) {
    const picker = await waitFor("#project-switch:enabled");
    picker.value = projectId(index);
    picker.dispatchEvent(new Event("change", { bubbles: true }));
    await waitFor(`[data-${view}="${projectId(index)}"]`);
}
(await waitFor("#projects:enabled")).click();
for (const index of [3, 4]) {
    const create = await waitFor("#catalog-new:enabled");
    if (create.getAttribute("aria-pressed") !== "true") create.click();
    await waitFor("#catalog-new[aria-pressed=true]:enabled");
    await enter("#catalog-name", "Project " + index);
    (await waitFor(`[data-recover="${projectId(index)}"]:enabled`)).click();
    (await waitFor("#catalog-attach:enabled")).click();
    (await waitFor("#catalog-linked:enabled")).click();
    await waitFor("#catalog-location[data-linked=true]");
    await enter("#catalog-location", "fixture/" + index);
    await enter("#catalog-checks", "test " + index);
    (await waitFor("#catalog-save:enabled")).click();
    await waitFor("#catalog-name:enabled");
}
dioxus.send("drafts");
(await waitFor("#new-request:enabled")).click();
await waitFor(`[data-draft="${projectId(4)}"]`);
for (const [brief, hint] of [["Find bugs in checkout", "Journeys"], ["Il report non funziona", "Report"],
    ["Build a new app", "Product"], ["Draft 4", "Feature"]]) {
    await enterDraft("#request-brief", brief);
    await waitFor(`[data-suggestion="${hint}"]`);
    if (shell.querySelector(".request-repo input").checked) throw new Error("A suggestion selected a repository");
}
await enterDraft("#request-references", "docs/csv.md");
const advanced = await waitFor(".request-editor details > summary");
advanced.focus();
if (document.activeElement !== advanced) throw new Error("Cannot reach advanced request fields");
advanced.click();
await waitFor(".request-editor details[open]");
const mode = await waitFor("#request-mode:enabled");
await waitFor("#authorize-automation:disabled");
if (shell.querySelector("#authorize-automation").checked) throw new Error("Automation consent must start off");
mode.value = "Supervised";
mode.dispatchEvent(new Event("change", { bubbles: true }));
(await waitFor("#request-save-mode:enabled")).click();
await waitFor('#request-mode[data-saved="Supervised"]:enabled');
await enterDraft("#request-criteria", "Criteria 4");
await enterDraft("#request-conventions", "Conventions 4");
// Wait for the settings-backed scope editor before toggling its repository.
await waitFor("#planning-model:enabled");
if (shell.querySelector("#authorize-automation")) throw new Error("Supervised mode offered automatic execution");
(await waitFor(".request-repo input:enabled")).click();
// The offline launch controls are disabled before and after selection.
// The grant appears only once the project has processed the change.
await waitFor(".request-scope .plan-grant");
if ((await waitFor('[id^="plan-write-"]')).value !== "") throw new Error("Implicit write access");
await waitFor("#generate-plan:disabled");
await waitFor("#plan-consent:disabled");
const model = await waitFor("#planning-model:enabled");
if (model.value !== "sol" || !model.querySelector('option[value="astra"]')) {
    throw new Error("Missing original planning choices");
}
model.value = "sol-high";
model.dispatchEvent(new Event("change", { bubbles: true }));
for (const language of [initialLanguage, nextLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const option = await waitFor('#planning-model option[value="sol-high"]');
    const label = language === "it" ? "gpt-6.2-sol · Alto" : "gpt-6.2-sol · High";
    if (!option.selected || option.textContent !== label) {
        throw new Error("Planning selection changed with the locale");
    }
}
await switchTo(3, "draft");
if ((await waitFor("#planning-model:enabled")).value !== "sol" || shell.querySelector("#request-brief").value || shell.querySelector(".request-repo input").checked) {
    throw new Error("Project inherited a previous request");
}
await waitFor('#request-mode[data-saved="Autonomous"]');
if (shell.querySelector("#request-references").value) throw new Error("Shared request reference");
await enterDraft("#request-brief", "Draft 3");
await switchTo(4, "draft");
if ((await waitFor("#planning-model:enabled")).value !== "sol-high" ||
    shell.querySelector("#request-brief").value !== "Draft 4" ||
    shell.querySelector("#request-mode").value !== "Supervised" ||
    shell.querySelector("#request-references").value !== "docs/csv.md" ||
    shell.querySelector("#request-criteria").value !== "Criteria 4" ||
    shell.querySelector("#request-conventions").value !== "Conventions 4" ||
    !shell.querySelector(".request-repo input").checked) {
    throw new Error("Project lost its request fields or repositories");
}
dioxus.send("runs");
(await waitFor("#runs:enabled")).click();
for (const index of [4, 3]) {
    if (index === 3) await switchTo(3, "dashboard");
    (await waitFor(`[data-run="43000000-0000-4000-8000-0000000000${index}0"]`)).click();
    await waitFor('[data-task="step-1"]');
    if (index === 4) {
        (await waitFor(".run-tasks button:nth-child(2)")).click();
        await waitFor('[data-task="step-2"]');
    }
}
await switchTo(4, "dashboard");
const savedTask = await waitFor('[data-task="step-2"]');
if (!savedTask.textContent.includes("Project 4 task 2") || shell.querySelectorAll(".run-row").length !== 2) {
    throw new Error("Run or task selection crossed project boundaries");
}
// Inspect the saved task through Canvas. The missing provider cannot supply
// a price. Refresh and switch presentation without replacing the graph.
(await waitFor("#open-pipeline:enabled")).click();
const currentTask = await waitFor('.live-inspector[data-task="step-2"]');
const evidence = await waitFor(".live-inspector .task-evidence > summary");
evidence.focus();
if (document.activeElement !== evidence) throw new Error("Cannot focus task evidence");
evidence.click();
await waitFor(".live-inspector .task-evidence[open] .fact-section");
const cost = shell.lang === "it" ? "Costo rilevato" : "Observed cost";
const unknown = shell.lang === "it" ? "Sconosciuto" : "Unknown";
if (!Array.from(currentTask.querySelectorAll("dt")).some(term =>
    term.textContent === cost && term.nextElementSibling?.textContent === unknown)) {
    throw new Error("Missing usage was presented as an observed price");
}
const list = await waitFor(".map-tools button:nth-child(2)");
list.click();
const second = await waitFor('.map-list [data-node="step-2"][aria-pressed=true]');
second.focus();
second.dispatchEvent(new KeyboardEvent("keydown", {key: "Home", bubbles: true}));
await waitFor('.live-inspector[data-task="step-1"]');
(await waitFor("#refresh-project")).click();
(await waitFor(".map-tools button:first-child")).click();
await waitFor('.map-window [data-node="step-1"][aria-pressed=true]');
if (!second.isConnected) throw new Error("Refreshing replaced the focused graph");
(await waitFor("#changes")).click();
await waitFor('.changes-layout [data-task="step-1"]');
// A proposal created before registration stays inspectable offline. The
// linked registration must not confer permission to approve an old plan.
(await waitFor("#open-review:enabled")).click();
(await waitFor(".map-node")).click();
await waitFor('[data-legacy-task="step-1"]');
if (shell.querySelector("#approve-plan,#continue-plan,#edit-task")) {
    throw new Error("A legacy proposal was granted review permissions");
}
dioxus.send("overview");
(await waitFor("#overview:enabled")).click();
// Wait for one connected Overview snapshot. A concurrent Inbox count
// refresh can replace the decision card between independent awaits.
const stop = await until(() => shell.querySelector(".overview-grid")
    && shell.querySelector('.decision-cards [data-budget]:enabled'), () => "Missing budget card");
if (!stop.textContent.includes("step-2") || !stop.textContent.includes("2 / 2")
    || !(stop.compareDocumentPosition(shell.querySelector(".overview-grid")) & Node.DOCUMENT_POSITION_FOLLOWING)) {
    throw new Error("Missing exhausted retry before active work");
}
stop.click();
await waitFor(".inbox-heading h1");
(await until(() => shell.querySelector(".budget-decision .inbox-footer .primary:enabled"),
    () => "Budget decision did not load in Inbox", 6000)).click();
await until(() => shell.querySelector(".inbox-heading h1")?.textContent.endsWith("· 1")
    && !shell.querySelector(".budget-decision")
    && shell.querySelector('[data-recovery-run="43000000-0000-4000-8000-000000000041"]'),
    () => "Budget response did not leave the original project recovery notice");
(await waitFor("#overview:enabled")).click();
await waitFor(".workspace-repo");
await until(() => shell.querySelector('[data-recovery-overview="43000000-0000-4000-8000-000000000041"]')
    && shell.querySelector("#inbox .badge")?.textContent === "1"
    && !shell.querySelector(".decision-cards [data-budget]"),
    () => "Overview did not retain only the original recovery item");
for (const index of [4, 3]) {
    if (index === 3) await switchTo(3, "dashboard");
    const running = await waitFor(`[data-run="43000000-0000-4000-8000-0000000000${index}1"]`);
    if (!running.textContent.includes(`Project ${index} running`) || shell.querySelectorAll(".run-row").length !== 1) {
        throw new Error("Overview did not isolate the active request");
    }
    const language = index === 4 ? nextLanguage : initialLanguage;
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const unavailable = language === "it" ? "T3 Code non disponibile" : "T3 Code unavailable";
    const linked = language === "it" ? "Collegato via T3" : "T3 linked";
    const repository = await waitFor(".workspace-repo");
    if (!repository.textContent.includes(linked) || !repository.textContent.includes("fixture/" + index)
        || !shell.querySelector(".workspace-offline")?.textContent.includes(unavailable)) {
        throw new Error("Missing localized linked origin or offline notice");
    }
}
// Jump directly to a different project and verify both the picker and run.
for (const index of [3, 4]) {
    const row = await waitFor(`[data-monitor="${projectId(index)}"]`);
    if (!row.textContent.includes(`Project ${index} running`) || !row.querySelector(".monitor-top button")
        || !row.textContent.includes(initialLanguage === "it" ? "Controlla lo stato originale" : "Check original status")) {
        throw new Error("Missing cross-project activity or Inbox");
    }
}
const peerRun = "43000000-0000-4000-8000-000000000041";
(await waitFor(`[data-monitor-run="${peerRun}"]`)).click();
await waitFor(".live-workspace #run-switch");
if (shell.querySelector("#project-switch").value !== projectId(4) ||
    shell.querySelector("#run-switch").value !== peerRun) throw new Error("Monitor jump selected the wrong project or run");
await switchTo(3, "dashboard");
dioxus.send("agents");
(await waitFor("#agents:enabled")).click();
await waitFor('[data-agents-revision="0"]');
const baseline = '.agent-row[data-role="Developer"][data-template="true"]';
if (shell.querySelectorAll('.agent-row[data-template="true"]').length !== 12 || shell.querySelector("#agent-save")) {
    throw new Error("Missing or mutable built-in profiles");
}
(await waitFor(baseline)).click();
await waitFor(baseline + '[aria-pressed=true]');
(await waitFor("#agent-duplicate:enabled")).click();
await waitFor('[data-agents-revision="1"]');
const originalName = (await waitFor("#agent-name:enabled")).value;
await enter("#agent-name", "Scoped worker");
await enter("#agent-limit-0", "0");
await waitFor(".agent-panel [role=alert]");
if (!shell.querySelector("#agent-save:disabled")) throw new Error("Invalid deadline could be saved");
await enter("#agent-limit-0", "10");
const network = await waitFor("#agent-tool-Network");
network.focus();
if (document.activeElement !== network) throw new Error("Permission is not focusable");
network.click();
await waitFor("#agent-unsupported");
languageButton.click();
await verifyMetadata(nextLanguage);
if (network.checked || shell.querySelector("#agent-name").value !== "Scoped worker") {
    throw new Error("Language switch discarded draft agent permissions");
}
(await waitFor("#agent-save:enabled")).click();
await waitFor('[data-agents-revision="2"]');
await waitFor('[data-profile-version="2"]');
(await waitFor("#agent-select-Worker:enabled")).click();
await waitFor('[data-agents-revision="3"]');
if (!shell.querySelector('[data-slot="Worker"]').textContent.includes("Scoped worker")) {
    throw new Error("Worker assignment lost");
}
(await waitFor("#new-request:enabled")).click();
const preview = await waitFor(".agent-restrictions");
if (!preview.textContent.includes("Scoped worker") || !preview.querySelector(".notice")) {
    throw new Error("The new request hid unsupported worker permissions");
}
(await waitFor("#agents:enabled")).click();
(await waitFor('[data-slot="Worker"]')).click();
await waitFor("#agent-unsupported");
(await waitFor("#agent-reset:enabled")).click();
await waitFor('[data-agents-revision="4"]');
if ((await waitFor("#agent-name")).value !== originalName || !shell.querySelector("#agent-tool-Network").checked) {
    throw new Error("Reset did not restore the built-in profile");
}
(await waitFor(baseline)).click();
await waitFor(baseline + '[aria-pressed=true]');
if (shell.querySelector("#agent-save") || shell.querySelector(baseline).textContent.includes("Scoped worker")) {
    throw new Error("Editing a duplicate mutated the original");
}
dioxus.send("routing");
(await waitFor("#routing-open")).click();
await waitFor('.route-entry[data-chosen="true"]');
if (shell.querySelectorAll(".route-modes button").length !== 6) throw new Error("Missing execution profile");
(await waitFor('[data-mode="Custom"]')).click();
await waitFor("#routing-save:disabled");
(await waitFor('[data-add="TerraHigh"]')).click();
await waitFor("#routing-save:enabled");
(await waitFor('[data-add="SolMedium"]')).click();
await waitFor(".priority-choice:nth-child(2)");
(await waitFor("#routing-save:enabled")).click();
await waitFor('[data-routing-revision="1"]');
if (!shell.querySelector('.route-entry[data-chosen="true"] summary').textContent.toLowerCase().includes("terra")) {
    throw new Error("Custom priority was not applied");
}
(await waitFor("#new-request:enabled")).click();
await waitFor("#request-routing .route-log:nth-of-type(3)");
if (!shell.querySelector("#request-routing").textContent.toLowerCase().includes("terra")) throw new Error("Lost project routing policy");
// Save independent project copies through the same desktop controls as the
// operator, then remount the library to verify the persisted assignments.
(await waitFor("#agents:enabled")).click();
for (const [role, slot, revision] of [["Developer", "Worker", 5], ["CodeReviewer", "Reviewer", 7]]) {
    const template = `.agent-row[data-role="${role}"][data-template="true"]`;
    (await waitFor(template + ":enabled")).click();
    await waitFor(template + "[aria-pressed=true]");
    const choice = await waitFor("#agent-copy-model:enabled");
    choice.focus();
    if (document.activeElement !== choice) throw new Error("Cannot focus project model choice");
    choice.value = "2";
    choice.dispatchEvent(new Event("change", { bubbles: true }));
    (await waitFor('#agent-duplicate[data-model="TerraHigh"]:enabled')).click();
    await waitFor(`[data-agents-revision="${revision}"]`);
    (await waitFor(`#agent-select-${slot}:enabled`)).click();
    await waitFor(`[data-agents-revision="${revision + 1}"] [data-slot="${slot}"][data-model="TerraHigh"]`);
}
(await waitFor("#new-request:enabled")).click();
await waitFor(".agent-restrictions");
(await waitFor("#agents:enabled")).click();
await waitFor('[data-agents-revision="8"]');
for (const slot of ["Worker", "Reviewer"]) {
    await waitFor(`[data-slot="${slot}"][data-model="TerraHigh"]`);
}
await waitFor('[data-slot="Planner"][data-model="Inherit"]');
dioxus.send("analytics");
(await waitFor("#analytics:enabled")).click();
await waitFor(".analytics-detail .route-history");
for (const language of [initialLanguage, nextLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const group = await waitFor("#analytics-group");
    group.focus();
    if (document.activeElement !== group) throw new Error("Cannot focus usage grouping");
    for (const axis of ["agent", "model", "observed", "executed", "feature", "role"]) {
        group.value = axis;
        group.dispatchEvent(new Event("change", { bubbles: true }));
        const table = await waitFor(`[data-axis="${axis}"] table`);
        if (table.getAttribute("aria-label") !== (language === "it" ? "Simulazione" : "Simulation") ||
            !table.querySelector(".ai-total").textContent.includes("1720")) {
            throw new Error("Incorrect start grouping or simulation label");
        }
        const groups = table.querySelectorAll(".group-runs");
        if (groups.length !== (["observed", "feature"].includes(axis) ? 2 : 1)) throw new Error("Wrong usage group count");
        if (axis === "model" && !groups[0].textContent.includes("sol")) throw new Error("Lost requested model");
        if (axis === "feature") {
            if (!groups[1].textContent.includes(language === "it" ? "Esecuzione" : "Run") ||
                groups[1].querySelector("code").textContent === groups[0].querySelector("code").textContent) {
                throw new Error("Ambiguous imported request");
            }
            groups[0].focus();
            if (document.activeElement !== groups[0]) throw new Error("Cannot focus usage group");
            groups[0].click();
            const clear = await waitFor("#analytics-all-runs");
            if (shell.querySelectorAll(".analytics-list button[aria-pressed]").length !== 1 ||
                !shell.querySelector(".ai-budget").textContent.includes(groups[0].querySelector("code").textContent)) {
                throw new Error("Feature did not select its own run");
            }
            clear.click();
            await until(() => !shell.querySelector("#analytics-all-runs"), () => "Stale feature filter");
        }
    }
    const start = await waitFor(".ai-start summary");
    start.focus();
    if (document.activeElement !== start) throw new Error("Cannot focus AI receipt");
    start.click();
    await waitFor(".ai-start[open] .analytics-facts");
    start.click();
}
if (shell.querySelectorAll(".analytics-list button").length !== 2 ||
    shell.querySelector("#analytics-measured").textContent === "0 s") {
    throw new Error("Missing project data or fabricated hands-on time");
}
await enter("#analytics-seconds", "-1");
await waitFor(".active-time [role=alert]");
if (!shell.querySelector("#analytics-save:disabled")) throw new Error("Negative time can be saved");
await enter("#analytics-seconds", "42");
(await waitFor("#analytics-save:enabled")).click();
await until(() => shell.querySelector("#analytics-measured")?.textContent === "42 s" &&
    shell.querySelector('[data-time-revision="1"]'), () => "Active seconds were not saved");
(await waitFor("#analytics-export:enabled")).click();
await waitFor("#analytics-receipt");
dioxus.send("defects");
(await waitFor("#defects:enabled")).click();
await waitFor("#journey-unavailable");
const historical = await waitFor(".defect-record > summary");
historical.focus();
if (document.activeElement !== historical) throw new Error("Observation is not focusable");
historical.click();
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const title = language === "it" ? "Difetti" : "Defects";
    const missing = language === "it" ? "Nessun risultato registrato" : "No check result recorded";
    if (shell.querySelector(".defects h1")?.textContent !== title ||
        !historical.textContent.includes("cart-check") ||
        !shell.querySelector(".defect-record[open] .notice")?.textContent.includes(missing) ||
        shell.querySelector("#journey-run") || shell.querySelector(".defect-record .bug-report") ||
        shell.querySelector("#authorize-verification-recovery") ||
        !shell.querySelector(".defect-record .release-check:disabled") ||
        !shell.querySelector(".defect-evidence")?.textContent.includes("48000000-0000-4000-8000-000000000001")) {
        throw new Error("Linked project lost the offline observation or enabled local actions");
    }
}
const confirmedStop = await waitFor(".defect-recovery input:enabled");
confirmedStop.click();
(await waitFor(".defect-record .release-check:enabled")).click();
await until(() => !shell.querySelector(".defect-record .release-check")
    && shell.querySelector('.defect-record [data-state="Inconclusive"]')
    && !shell.querySelector(".defect-attempt,.defect-record .bug-report,#authorize-verification-recovery"),
    () => "Acknowledging a lost check replayed it or exposed a repair");
result = `${width}x${height}, Axiom, T3 setup, agent profiles, recovery, routing and analytics, offline projects and inbox, isolated tasks and drafts, blocked implementation, delivery and links, ${initialLanguage} -> ${nextLanguage}`;

} catch (error) {
    result = "SMOKE_ERROR " + error.message;
}

// Keep the WebView query alive until the host has received the terminal event.
dioxus.send("SMOKE_RESULT " + result);
await dioxus.recv();
