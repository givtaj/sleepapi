(() => {
  const button = document.getElementById("copy-command");
  const commands = document.getElementById("commands");
  const status = document.getElementById("copy-status");
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(commands.textContent);
      button.textContent = "Copied";
      status.textContent = "Local run commands copied.";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(commands);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = "Text selected";
      status.textContent = "Commands selected. Use your device’s copy command.";
    }
  });
})();
