(async () => {
    const get = id => document.getElementById(id);
    async function waitFor(test, label) {
        for (let i = 0; i < 50; i++) {
            if (test()) return;
            await new Promise(resolve => setTimeout(resolve, 50));
        }
        throw new Error(label);
    }
    const matches = (count, cents) =>
        get("rows").rows.length === count && get("total").textContent.trim() === cents;
    function set(id, value) {
        get(id).value = value;
        for (const event of ["input", "change"])
            get(id).dispatchEvent(new Event(event, { bubbles: true }));
    }
    await waitFor(() => matches(6, "6076"), "initial rows and total");
    for (const id of ["from", "to", "category"]) {
        if (!get(id)?.labels?.length) throw new Error("Missing labeled control " + id);
    }
    set("from", "2026-02-02");
    set("to", "2026-02-03");
    set("category", "Food");
    get("apply").click();
    await waitFor(() => matches(1, "1275") && get("rows").innerText.includes("Lunch"), "combined filters");
    const link = new URL(get("export").href);
    if (link.origin !== location.origin || link.pathname !== "/api/expenses.csv" ||
        ["from", "to", "category"].some(id => link.searchParams.get(id) !== get(id).value))
        throw new Error("Filtered CSV link");
    set("from", "2026-02-04");
    get("apply").click();
    await waitFor(() => get("error").getClientRects().length && get("error").innerText.trim(), "visible error");
    for (const id of ["from", "to", "category"]) set(id, "");
    get("apply").click();
    await waitFor(() => matches(6, "6076"), "clear filters");
    window.testResult = "PASS browser";
})().catch(error => { window.testResult = String(error); });
