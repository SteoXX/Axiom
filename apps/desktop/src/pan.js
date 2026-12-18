// Pointer capture keeps a drag local even when it crosses a task or leaves
// the canvas. Touch and trackpad gestures keep native scrolling.
const panel = document.querySelector(".map-board")?.closest(".map-window, .map-list");
if (panel && !panel.dataset.drag) {
    panel.dataset.drag = "ready";
    panel.addEventListener("pointerdown", event => {
        if (event.button !== 0 || event.pointerType !== "mouse" ||
            event.target.closest("button") || !panel.matches(".map-window")) return;
        event.preventDefault();
        panel.setPointerCapture(event.pointerId);
        const x = event.clientX + panel.scrollLeft;
        const y = event.clientY + panel.scrollTop;
        panel.dataset.drag = "active";
        panel.onpointermove = move => panel.scrollTo(x - move.clientX, y - move.clientY);
        panel.onlostpointercapture = () => {
            panel.dataset.drag = "ready";
            panel.onpointermove = null;
        };
    });
}
