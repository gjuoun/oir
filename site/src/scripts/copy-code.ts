// Attach an icon-only copy button to every rendered code block (article.prose pre).
// Docs markdown blocks come from shiki; the home page quick-start block is static markup.
// The button copies the block's code text and flips to a check icon for 1.5s.

const COPY_ICON = `<svg class="copy-code-icon copy-code-icon-copy" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg>`;
const CHECK_ICON = `<svg class="copy-code-icon copy-code-icon-check" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path d="M20 6 9 17l-5-5"></path></svg>`;

const COPY_MS = 1500;

function labels(): { copy: string; copied: string } {
  // DocsLayout sets both attributes per page language; the script carries no copy of its own.
  const data = document.body.dataset;
  const copy = data.copyLabel ?? "";
  return { copy, copied: data.copiedLabel ?? copy };
}

async function writeClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Permission denied or an insecure context: fall back to execCommand below.
    }
  }
  const box = document.createElement("textarea");
  box.value = text;
  box.setAttribute("readonly", "");
  box.style.position = "fixed";
  box.style.top = "0";
  box.style.left = "-9999px";
  document.body.append(box);
  box.select();
  const ok = document.execCommand("copy");
  box.remove();
  if (!ok) throw new Error("copy command was rejected");
}

function mount(copyLabel: string, copiedLabel: string, pre: HTMLPreElement): void {
  const wrapper = document.createElement("div");
  wrapper.className = "code-block";
  pre.replaceWith(wrapper);
  wrapper.append(pre);

  const button = document.createElement("button");
  button.type = "button";
  button.className = "copy-code";
  button.setAttribute("aria-label", copyLabel);
  button.innerHTML = COPY_ICON + CHECK_ICON;

  let reset: number | undefined;
  button.addEventListener("click", async () => {
    try {
      await writeClipboard(pre.textContent ?? "");
    } catch {
      return;
    }
    button.dataset.copied = "true";
    button.setAttribute("aria-label", copiedLabel);
    window.clearTimeout(reset);
    reset = window.setTimeout(() => {
      delete button.dataset.copied;
      button.setAttribute("aria-label", copyLabel);
    }, COPY_MS);
  });

  wrapper.append(button);
}

const { copy, copied } = labels();
for (const pre of document.querySelectorAll<HTMLPreElement>("article.prose pre")) {
  mount(copy, copied, pre);
}
