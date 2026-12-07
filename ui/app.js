"use strict";

const byId = id => document.getElementById(id);
const panes = new Map();
const tabList = byId("tabs");
const dialog = byId("confirmation");
const svgNS = "http://www.w3.org/2000/svg";
let active = null;
let fitFrame = 0;
let noticeTimer;
let confirmation = null;

function post(action, fields = {}) {
    window.webkit.messageHandlers.host.postMessage(JSON.stringify({action, ...fields}));
}

function icon(name) {
    const svg = document.createElementNS(svgNS, "svg");
    const use = document.createElementNS(svgNS, "use");
    use.setAttribute("href", "#" + name);
    svg.setAttribute("aria-hidden", "true");
    svg.append(use);
    return svg;
}

function notice(message) {
    const box = byId("notice");
    box.querySelector("span").textContent = message;
    box.hidden = !message;
    clearTimeout(noticeTimer);
    if (message) noticeTimer = setTimeout(() => { box.hidden = true; }, 8000);
}

function makeTerminal(id) {
    const element = document.createElement("section");
    element.className = "pane";
    element.id = "pane-" + id;
    element.setAttribute("role", "tabpanel");
    element.setAttribute("aria-labelledby", "tab-" + id);
    element.hidden = true;
    byId("terminals").append(element);
    const terminal = new Terminal({
        fontFamily: 'Menlo, Monaco, monospace',
        fontSize: 13,
        lineHeight: 1.18,
        cursorBlink: false,
        scrollback: 500,
        theme: {
            background: "#171a1f", foreground: "#f0f3f5", cursor: "#c5f5e1",
            selectionBackground: "#455d65", black: "#282e34", brightBlack: "#919ba5"
        }
    });
    const fit = new FitAddon.FitAddon();
    terminal.loadAddon(fit);
    terminal.open(element);
    terminal.onData(data => post("input", {id, data}));
    return {element, terminal, fit, size: ""};
}

function fitActive() {
    fitFrame = 0;
    const pane = panes.get(active);
    if (!pane || pane.element.hidden || pane.element.clientWidth <= 0) return;
    pane.fit.fit();
    const {cols, rows} = pane.terminal;
    const size = cols + "x" + rows;
    if (size !== pane.size) {
        pane.size = size;
        post("resize", {id: active, cols, rows});
    }
}
function scheduleFit() {
    if (!fitFrame) fitFrame = requestAnimationFrame(fitActive);
}

function output(id, encoded) {
    const pane = panes.get(id);
    const drained = () => post("drained", {id});
    if (!pane) { drained(); return; }
    try {
        const binary = atob(encoded);
        const bytes = new Uint8Array(binary.length);
        for (let index = 0; index < bytes.length; index++) bytes[index] = binary.charCodeAt(index);
        pane.terminal.write(bytes, drained);
    } catch (error) {
        drained();
        notice("Terminal output could not be displayed.");
    }
}

function tabItem(tab, selected) {
    const isActive = tab.id === selected;
    const group = document.createElement("div");
    group.className = "tab" + (isActive ? " selected" : "");
    group.setAttribute("role", "presentation");
    const button = document.createElement("button");
    button.className = "tab-main";
    button.id = "tab-" + tab.id;
    button.title = tab.title + (tab.finished ? " · Finished" : "");
    button.setAttribute("role", "tab");
    button.setAttribute("aria-selected", String(isActive));
    button.setAttribute("aria-controls", "pane-" + tab.id);
    button.tabIndex = isActive ? 0 : -1;
    const label = document.createElement("span");
    label.className = "tab-label";
    label.textContent = button.title;
    button.append(icon("command"), label);
    button.onclick = () => {
        if (isActive) panes.get(selected)?.terminal.focus();
        else post("select", {id: tab.id});
    };
    group.append(button);
    if (isActive) {
        const close = document.createElement("button");
        close.className = "tab-close";
        close.title = "Close tab (⌘W)";
        close.setAttribute("aria-label", "Close " + tab.title);
        close.append(icon("close"));
        close.onclick = () => post("close", {id: tab.id});
        group.append(close);
    }
    return group;
}

function sessions(tabs, selected) {
    const previous = active;
    const available = new Set(tabs.map(tab => tab.id));
    active = available.has(selected) ? selected : null;
    for (const [id, pane] of panes) {
        if (!available.has(id)) {
            pane.terminal.dispose();
            pane.element.remove();
            panes.delete(id);
        }
    }
    for (const tab of tabs) {
        if (!panes.has(tab.id)) panes.set(tab.id, makeTerminal(tab.id));
        panes.get(tab.id).element.hidden = tab.id !== active;
    }
    tabList.replaceChildren(...tabs.map(tab => tabItem(tab, active)));
    byId("tabs-empty").hidden = tabs.length > 0;
    byId("empty").hidden = active !== null;
    if (active !== null) {
        if (previous !== active) {
            byId("tab-" + active)?.scrollIntoView({block: "nearest", inline: "nearest"});
            if (!dialog.open) panes.get(active).terminal.focus();
        }
        scheduleFit();
    }
}

function recents(entries) {
    const rows = entries.map(({id, title}) => {
        const button = document.createElement("button");
        button.className = "recent";
        button.title = title || "Untitled session";
        const text = document.createElement("span");
        text.textContent = button.title;
        button.setAttribute("aria-label", "Resume " + button.title);
        button.append(icon("bubble"), text);
        button.onclick = () => post("recent", {id});
        return button;
    });
    byId("recents").replaceChildren(...rows);
    byId("history-empty").hidden = rows.length > 0;
}

function ask(title, label, action, fields) {
    if (dialog.open) return;
    byId("confirm-title").textContent = title;
    byId("proceed").textContent = label;
    confirmation = {action, fields};
    dialog.returnValue = "";
    dialog.showModal();
}
dialog.addEventListener("close", () => {
    const choice = confirmation;
    confirmation = null;
    if (choice && dialog.returnValue === "confirm") post(choice.action, choice.fields);
    else panes.get(active)?.terminal.focus();
});

document.querySelectorAll("[data-action]").forEach(button => {
    button.addEventListener("click", () => post(button.dataset.action));
});
byId("notice").querySelector("button").onclick = () => notice("");
tabList.addEventListener("keydown", event => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    const buttons = Array.from(tabList.querySelectorAll('[role="tab"]'));
    if (!buttons.length) return;
    const index = buttons.findIndex(button => button.getAttribute("aria-selected") === "true");
    const offset = event.key === "ArrowRight" ? 1 : -1;
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length-1 : (index+offset+buttons.length)%buttons.length;
    event.preventDefault();
    buttons[next].click();
});
new ResizeObserver(scheduleFit).observe(byId("terminals"));
document.fonts.ready.then(scheduleFit);
window.codexUI = {
    sessions, recents, output, notice,
    confirmClose: id => ask("End this Codex session?", "End Session", "confirmedClose", {id}),
    confirmQuit: () => ask("Quit and end active sessions?", "End and Quit", "confirmedQuit", {})
};
post("ready");
