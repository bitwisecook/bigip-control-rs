// SPDX-License-Identifier: MIT
(() => {
    const diagrams = Array.from(document.querySelectorAll("pre.mermaid > code"), (code) => ({
        source: code.textContent,
        block: code.parentElement,
    }));
    const scheme = matchMedia("(prefers-color-scheme: dark)");
    let pending = Promise.resolve();
    let revision = 0;

    function update() {
        const version = ++revision;
        pending = pending.then(async () => {
            if (version !== revision) return;
            mermaid.initialize({
                startOnLoad: false,
                securityLevel: "strict",
                theme: scheme.matches ? "dark" : "default",
            });
            for (const [index, diagram] of diagrams.entries()) {
                try {
                    const { svg } = await mermaid.render(`manual-mermaid-${version}-${index}`, diagram.source);
                    diagram.block.innerHTML = svg;
                    diagram.block.dataset.rendered = "";
                } catch (error) {
                    console.error("Could not render a Mermaid diagram", error);
                }
            }
        });
    }

    scheme.addEventListener("change", update);
    update();
})();
