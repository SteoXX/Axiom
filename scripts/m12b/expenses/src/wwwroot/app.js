function display(report) {
    const body = document.querySelector('#rows');
    body.replaceChildren();
    for (const item of report.items) {
        const row = body.insertRow();
        for (const value of [item.date, item.category, item.note, item.cents])
            row.insertCell().textContent = value;
    }
    document.querySelector('#total').textContent = report.totalCents;
}

fetch('/api/expenses').then(response => response.json()).then(display);
