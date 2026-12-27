// SPDX-License-Identifier: MIT

const phases = [...document.querySelectorAll(".phase")];
const links = [...document.querySelectorAll("nav a")];
const previous = document.querySelector("#previous");
const next = document.querySelector("#next");
const play = document.querySelector("#play");
const pause = document.querySelector("#pause");
const showAll = document.querySelector("#show-all");
const status = document.querySelector("#phase-status");
let timer = null;
let current = 0;
let overview = false;

function show(index) {
    current = Math.max(0, Math.min(index, phases.length - 1));
    phases.forEach((phase, position) => {
        phase.hidden = !overview && position !== current;
        phase.toggleAttribute("data-current", !overview && position === current);
    });
    links.forEach((link, position) => {
        if (!overview && position === current) {
            link.setAttribute("aria-current", "step");
        } else {
            link.removeAttribute("aria-current");
        }
    });
    status.textContent = overview
        ? `All ${phases.length} phases`
        : `Phase ${current + 1} of ${phases.length}`;
    showAll.setAttribute("aria-pressed", String(overview));
    previous.disabled = overview || current === 0;
    next.disabled = overview || current === phases.length - 1;
    play.disabled = timer !== null || next.disabled;
    pause.disabled = timer === null;
}

function stop() {
    window.clearInterval(timer);
    timer = null;
    show(current);
}

function showFragment() {
    const index = phases.findIndex(phase => `#${phase.id}` === window.location.hash);
    show(index < 0 ? 0 : index);
}

function advance(index) {
    overview = false;
    show(index);
    const fragment = `#${phases[current].id}`;
    try {
        window.history.replaceState(null, "", fragment);
    } catch (error) {
        if (error.name !== "SecurityError") {
            throw error;
        }
        window.location.hash = fragment;
    }
    if (current === phases.length - 1 && timer !== null) {
        stop();
    }
}

previous.addEventListener("click", () => { stop(); advance(current - 1); });
next.addEventListener("click", () => { stop(); advance(current + 1); });
play.addEventListener("click", () => {
    timer = window.setInterval(() => advance(current + 1), 4500);
    show(current);
});
pause.addEventListener("click", stop);
showAll.addEventListener("click", () => {
    overview = !overview;
    stop();
});
links.forEach((link, index) => link.addEventListener("click", event => {
    event.preventDefault();
    stop();
    advance(index);
}));
window.addEventListener("hashchange", showFragment);
showFragment();
document.querySelector("#timeline-controls").hidden = false;
