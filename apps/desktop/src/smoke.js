const shell = document.querySelector("main");
const heading = shell?.querySelector("h1");
const languageButton = shell?.querySelector("header button");
const initialLanguage = shell?.lang;
if (!heading || !languageButton || !["en", "it"].includes(initialLanguage)) {
    throw new Error("Unlocalized empty workspace or missing language control");
}

async function verifyMetadata(language) {
    // The Rust effect updates document metadata after the shell renders.
    for (let attempt = 0; attempt < 40; attempt++) {
        if (shell.lang === language && document.documentElement.lang === language && document.title === "Axiom") {
            return;
        }
        await new Promise(resolve => setTimeout(resolve, 50));
    }
    throw new Error(`Expected Axiom in ${language}. Got ${document.title}, html=${document.documentElement.lang}, main=${shell.lang}`);
}

async function verifySetup(language) {
    const expected = language === "it" ? "riavvia Axiom" : "restart Axiom";
    for (let attempt = 0; attempt < 60; attempt++) {
        const setup = shell.querySelector("#t3-setup");
        if (setup?.textContent.includes(expected) && setup.textContent.includes("AXIOM_T3_PATH") && setup.getBoundingClientRect().height > 0) {
            return;
        }
        await new Promise(resolve => setTimeout(resolve, 50));
    }
    throw new Error("Missing localized T3 setup guidance");
}

await verifyMetadata(initialLanguage);
await verifySetup(initialLanguage);
const { width, height } = heading.getBoundingClientRect();
const style = getComputedStyle(heading);
if (width <= 0 || height <= 0 || style.visibility !== "visible") {
    throw new Error(`Empty workspace heading lacks visible layout (${width}x${height})`);
}

const nextLanguage = initialLanguage === "en" ? "it" : "en";
languageButton.click();
await verifyMetadata(nextLanguage);
await verifySetup(nextLanguage);
// The smoke harness sets a missing CLI override. Linked mode must stay
// selected on failure and expose no local action in either language.
async function waitFor(selector) {
    for (let attempt = 0; attempt < 60; attempt++) {
        const element = shell.querySelector(selector);
        if (element) return element;
        await new Promise(resolve => setTimeout(resolve, 50));
    }
    throw new Error(`Missing linked view element ${selector}`);
}

(await waitFor("#linked:enabled")).click();
(await waitFor("#check-links")).click();
await waitFor(".links .notice");
for (const language of [nextLanguage, initialLanguage]) {
    if (language !== shell.lang) languageButton.click();
    await verifyMetadata(language);
    const expected = language === "it" ? "Percorso CLI non valido" : "Invalid CLI path";
    if (shell.querySelector("#start, #send, #inspect, .link")
        || !shell.querySelector(".links .notice")?.textContent.includes(expected)) {
        throw new Error("Missing CLI did not leave the linked view unavailable");
    }
}
return `${width}x${height}, Axiom, T3 setup and blocked links, ${initialLanguage} -> ${nextLanguage}`;
