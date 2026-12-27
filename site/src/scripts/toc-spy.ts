// Highlight the right-hand TOC entry for the heading currently in view.
// A rAF-throttled scroll handler is enough here: the TOC only lists h2/h3 of
// the page's own article, and a plain "last heading above the offset wins"
// rule also clears the highlight while the reader is above the first heading.

const TOC_SELECTOR = "[data-toc]";
const ACTIVE_ATTR = "data-active";
// A heading counts as "in view" once its top edge passes this many pixels
// below the viewport top — matching the sticky topbar + comfortable breathing room.
const OFFSET_PX = 112;

function linkTargets(toc: HTMLElement): Map<string, HTMLAnchorElement> {
  const targets = new Map<string, HTMLAnchorElement>();
  for (const anchor of toc.querySelectorAll<HTMLAnchorElement>('a[href^="#"]')) {
    const id = anchor.getAttribute("href")?.slice(1);
    if (id) targets.set(id, anchor);
  }
  return targets;
}

function collectHeadings(targets: Map<string, HTMLAnchorElement>): HTMLElement[] {
  const headings: HTMLElement[] = [];
  for (const id of targets.keys()) {
    const heading = document.getElementById(id);
    if (heading) headings.push(heading);
  }
  headings.sort((a, b) =>
    a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1,
  );
  return headings;
}

function watch(toc: HTMLElement): void {
  const targets = linkTargets(toc);
  const headings = collectHeadings(targets);
  if (headings.length === 0) return;

  let active: HTMLElement | null = null;
  const update = (): void => {
    let next: HTMLElement | null = null;
    for (const heading of headings) {
      if (heading.getBoundingClientRect().top <= OFFSET_PX) next = heading;
      else break;
    }
    if (next === active) return;
    if (active) targets.get(active.id)?.removeAttribute(ACTIVE_ATTR);
    active = next;
    if (active) targets.get(active.id)?.setAttribute(ACTIVE_ATTR, "true");
  };

  let frame = 0;
  const schedule = (): void => {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      update();
    });
  };

  window.addEventListener("scroll", schedule, { passive: true });
  window.addEventListener("resize", schedule);
  window.addEventListener("hashchange", schedule);
  update();
}

const toc = document.querySelector<HTMLElement>(TOC_SELECTOR);
if (toc) watch(toc);
