document.addEventListener("keydown", event => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k"
        && !event.repeat && !document.querySelector("dialog[open]")) {
        event.preventDefault();
        document.getElementById("open-menu")?.click();
    }
});
