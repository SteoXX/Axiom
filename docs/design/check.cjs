// Optional browser checks for the static design study. See README.md for setup.
const assert = require("node:assert/strict");
const { join } = require("node:path");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright-core");

const scenes = [
    "overview",
    "empty",
    "new",
    "offline",
    "pipeline",
    "list",
    "interrupted",
    "failed",
    "inbox",
    "approval",
    "stale",
];

async function inspect(page, scene, width) {
    const at = (selector) => page.locator(selector);
    const press = (selector, key = "Enter") => at(selector).press(key);
    assert.equal(await at("h1").count(), 1);
    if (scene === "empty") assert(await at(".blank button").isVisible());
    if (scene === "overview") {
        assert.equal(await at(".decision").count(), 2);
        assert.equal(await at(".people .active").count(), 1);
    }
    if (scene === "list") {
        assert(await at(".listing").isVisible());
        assert.match(await at('[data-index="4"] .dependency').innerText(), /03 \+ 04/);
    }
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    if (scene === "pipeline") {
        const it = (await at("html").getAttribute("lang")) === "it";
        assert.equal(await at("#in").getAttribute("aria-label"), it ? "Ingrandisci" : "Zoom in");
        assert.equal(await at("#out").getAttribute("aria-label"), it ? "Riduci" : "Zoom out");
        assert.equal(await at("#diagram button").count(), 6);
        assert.equal(await at("#list").getAttribute("aria-pressed"), String(width <= 750));
        await press("#graph");
        await press("#in");
        await press("#fit");
        await press('[data-index="2"]', "ArrowRight");
        assert.match(await at("aside").innerText(), /Backend/);
        await press("#list");
        assert.equal(await at('[data-index="3"]').getAttribute("aria-pressed"), "true");
        await press('[data-index="3"]', "ArrowDown");
        assert.match(await at("aside").innerText(), /03 \+ 04/);
        await press("#graph");
        assert.equal(await at('[data-index="4"]').getAttribute("aria-pressed"), "true");
        await page.keyboard.press("Control+k");
        assert(await at("dialog").isVisible());
        await page.keyboard.press("Escape");
        assert(await at("dialog").isHidden());
    }
    if (scene === "inbox") {
        await press('input[type="radio"]:checked', "ArrowRight");
        assert(await at('input[type="radio"]').last().isChecked());
        await at("textarea").fill("Other");
        await press(".answer button");
        assert.match(await at("output").innerText(), /Mockup/);
    }
    if (scene === "new") {
        assert(await at(".config button").isEnabled());
        assert(
            await page.evaluate(() =>
                [...document.querySelectorAll(".editor textarea")].every(
                    (el) => el.scrollHeight <= el.clientHeight + 1,
                ),
            ),
        );
    }
    if (scene === "offline") {
        assert(await at(".config button").isDisabled());
        assert(await at(".heading button").isEnabled());
    }
    if (["interrupted", "failed"].includes(scene)) {
        const warning = await at(".notice").innerText();
        for (const link of [".summary", "nav a[aria-current]"]) {
            await press(link);
            assert.equal(new URL(page.url()).searchParams.get("scene"), scene);
            assert.equal(await at(".notice").innerText(), warning);
        }
    }
    if (scene === "interrupted") {
        assert.equal(await at(".actions button:disabled").count(), 2);
        assert.match(await at(".notice").innerText(), /T-31.*T-32/);
        assert.match(await at("aside").innerText(), /Atlas · T3 Code/);
    }
    if (scene === "failed") assert.match(await at("aside").innerText(), /range.spec.ts · c791b1e/);
    if (["approval", "stale"].includes(scene)) {
        assert(await at(".answer summary").isVisible());
        await press(".answer summary");
        assert.match(await at(".answer details").innerText(), /R-081[\s\S]*reports[\s\S]*c8ef653/);
        assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
        await press(".answer summary");
    }
    if (scene === "approval") assert(await at(".answer .primary").isEnabled());
    if (scene === "stale") {
        async function expectExpired() {
            assert(await at(".answer .primary").isDisabled());
            assert(await at(".answer textarea").isDisabled());
            assert.match(await at(".notice").innerText(), /c8ef653 → 42bf2c9/);
        }
        await expectExpired();
        await press(".queue a[aria-current]");
        await expectExpired();
        await press(".queue a:first-child");
        assert.match(await at(".answer code").innerText(), /R-084/);
        assert(await at(".answer .primary").isEnabled());
        await press(".queue a:last-child");
        await expectExpired();
        await press("#review");
        await press('dialog a[href*="scene=approval"]');
        assert(await at(".answer .primary").isEnabled());
    }
}

async function check() {
    const browser = await chromium.launch({ channel: "chrome" });
    try {
        let count = 0;
        for (const design of ["a", "b"]) {
            for (const lang of ["en", "it"]) {
                for (const width of [320, 540, 750, 1500]) {
                    const page = await browser.newPage({
                        reducedMotion: "reduce",
                        offline: true,
                        viewport: { width, height: width === 750 ? 500 : 1000 },
                        deviceScaleFactor: width === 750 ? 2 : 1,
                    });
                    const errors = [];
                    page.on("pageerror", (e) => errors.push(e.message));
                    for (const scene of scenes) {
                        const url = pathToFileURL(join(__dirname, "index.html"));
                        url.search = new URLSearchParams({ design, scene, lang });
                        await page.goto(url.href);
                        const capture =
                            scene === "list"
                                ? width === 540 && lang === "it"
                                : width === 1500 && lang === "en";
                        if (capture && process.argv.includes("--capture")) {
                            await page.screenshot({
                                path: join(__dirname, "previews", `${design}-${scene}.png`),
                                fullPage: true,
                            });
                        }
                        try {
                            await inspect(page, scene, width);
                            assert.deepEqual(errors, []);
                        } catch (error) {
                            console.error({ design, lang, width, scene });
                            throw error;
                        }
                        count++;
                    }
                    await page.close();
                }
            }
        }
        console.log(`Passed ${count} offline mockup cases in Chrome ${browser.version()}.`);
    } finally {
        await browser.close();
    }
}

check().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
