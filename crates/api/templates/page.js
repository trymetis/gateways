"use strict";
(() => {
  const count = (n, one, many) => (n === 1 ? `1 ${one}` : `${n} ${many}`);
  const after = (minutes) => {
    if (minutes < 60) return `in ${count(minutes, "minute", "minutes")}`;
    const hours = count(Math.floor(minutes / 60), "hour", "hours");
    const rest = minutes % 60;
    return rest === 0 ? `in ${hours}` : `in ${hours} ${count(rest, "minute", "minutes")}`;
  };
  for (const time of document.querySelectorAll("time[data-until]")) {
    const until = Date.parse(time.dateTime);
    if (Number.isNaN(until)) continue;
    const clock = new Date(until).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
    const show = () => {
      const left = Math.ceil((until - Date.now()) / 60000);
      time.textContent = left > 0 ? `at ${clock}, ${after(left)}` : "now";
    };
    show();
    setInterval(show, 15000);
  }
  for (const button of document.querySelectorAll("[data-reveal]")) {
    const input = button.parentElement.querySelector("input");
    button.hidden = false;
    button.addEventListener("click", () => {
      const shown = input.type === "password";
      input.type = shown ? "text" : "password";
      button.setAttribute("aria-pressed", String(shown));
      button.setAttribute("aria-label", shown ? "Hide password" : "Show password");
    });
  }
  for (const form of document.querySelectorAll("form")) {
    form.addEventListener("submit", () => form.classList.add("busy"));
  }
  addEventListener("pageshow", () => {
    for (const form of document.querySelectorAll("form.busy")) form.classList.remove("busy");
  });
  const list = document.querySelector("[data-codes]");
  if (!list) return;
  const codes = Array.from(list.querySelectorAll("code"), (code) => code.textContent);
  const download = document.querySelector("[data-download]");
  download.hidden = false;
  download.addEventListener("click", () => {
    const text = `Recovery codes for ${list.dataset.account}\nEach code sets a new password once.\n\n${codes.join("\n")}\n`;
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([text], { type: "text/plain" }));
    link.download = "recovery-codes.txt";
    document.body.append(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  });
  const copy = document.querySelector("[data-copy]");
  if (!navigator.clipboard) return;
  copy.hidden = false;
  copy.addEventListener("click", () => {
    navigator.clipboard.writeText(codes.join("\n")).then(
      () => {
        const label = copy.querySelector("span");
        copy.classList.add("done");
        label.textContent = "Copied";
        setTimeout(() => {
          copy.classList.remove("done");
          label.textContent = "Copy";
        }, 2000);
      },
      () => {},
    );
  });
})();
