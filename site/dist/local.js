(() => {
  const status = document.getElementById("copy-status");
  const tabs = [...document.querySelectorAll(".sdk-tabs [role=tab]")];

  function selectTab(tab) {
    for (const other of tabs) {
      const selected = other === tab;
      other.setAttribute("aria-selected", String(selected));
      other.tabIndex = selected ? 0 : -1;
      document.getElementById(other.getAttribute("aria-controls")).hidden = !selected;
    }
  }
  tabs.forEach((tab, index) => {
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("keydown", event => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
      if (!step) return;
      const next = tabs[(index + step + tabs.length) % tabs.length];
      selectTab(next);
      next.focus();
    });
  });

  function source(button) {
    if (button.dataset.copy === "sdk") {
      return document.querySelector(".sdk-card [role=tabpanel]:not([hidden]) code");
    }
    return document.getElementById(button.dataset.copy);
  }

  for (const button of document.querySelectorAll("[data-copy]")) {
    button.hidden = false;
    button.addEventListener("click", async () => {
      const code = source(button);
      try {
        await navigator.clipboard.writeText(code.textContent);
        button.textContent = "Copied";
        status.textContent = "Copied.";
      } catch {
        const range = document.createRange();
        range.selectNodeContents(code);
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        button.textContent = "Selected";
        status.textContent = "Text selected. Use your device’s copy command.";
      }
      window.setTimeout(() => { button.textContent = "Copy"; }, 1800);
    });
  }
})();
