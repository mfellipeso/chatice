// Forms with data-method send JSON with that HTTP verb (PATCH, DELETE, ...) instead of a
// plain form post. On success: go to the Location header, data-back, or reload.
// On failure: show the {errors} from the reply next to the form.
const send = (url, method, body) =>
  fetch(url, { method, headers: { "content-type": "application/json", accept: "application/json" }, body: body && JSON.stringify(body) });
// A reply's JSON body; one without (a 204, a proxy error page) reads as {errors: [status text]}.
const readReply = (res) => res.json().catch(() => ({ errors: [res.statusText] }));
// The current page, freshly rendered by the server.
const fetchPage = async () => new DOMParser().parseFromString(await fetch(location.href).then((r) => r.text()), "text/html");
// A row's key fields: data-key, space-separated, default "item".
const keys = (row) => (row.dataset.key || "item").split(" ");
// Server errors are English and technical: the details go in el's tooltip; the returned text is
// one plain sentence in the user's language when plain, else the details.
const failure = (el, reply, res, plain) => {
  el.title = (reply.errors || [res.statusText]).join(" · ");
  return (plain && document.body.dataset.invalid) || el.title;
};
// Replaces el with its freshly rendered version, unless it is being edited.
const swap = (el, fresh) => {
  if (el && fresh && !el.querySelector(".cell input") && !el.contains(document.activeElement)) el.replaceWith(fresh);
};

document.addEventListener("submit", async (event) => {
  const form = event.target;
  const method = form.dataset.method;
  if (!method) return;
  event.preventDefault();
  if (form.dataset.confirm && !confirm(form.dataset.confirm)) return;
  const body = {};
  // The submitter's name/value is sent too, so one form can hold "put in" and "take out".
  for (const [key, raw] of new FormData(form, event.submitter)) {
    const v = String(raw).trim();
    body[key] = v === "true" ? true : v === "false" ? false : v === "" ? null : v;
  }
  form.querySelector(".form-errors")?.remove();
  const res = await send(form.action, method, method === "DELETE" ? undefined : body);
  if (res.ok && form.closest(".rows tbody tr[data-url]") && form.querySelector(".check")) {
    await syncRows(form.closest("tbody"), form.closest("tr"));
    return;
  }
  if (res.ok) {
    const to = form.dataset.back || (method === "POST" && form.dataset.follow ? res.headers.get("location") : null);
    if (to) location.assign(to);
    else await refresh(form);
    return;
  }
  const reply = await readReply(res);
  const p = document.createElement("p");
  p.className = "form-errors error";
  p.setAttribute("role", "alert");
  // 422 is a value the server could not take; other errors arrive in words.
  p.textContent = "✗ " + failure(p, reply, res, res.status === 422);
  form.append(p);
});

// Notion-style cells: click a .cell to edit it in place; leaving it (blur or Enter) saves
// just that field with PATCH. Escape cancels. A new row is only created (POST) once its
// item name is filled in.
function openCell(cell) {
  if (cell.querySelector("input")) return;
  const input = document.createElement("input");
  input.type = "text";
  input.value = cell.dataset.value ?? cell.textContent.trim();
  if (cell.classList.contains("money")) input.inputMode = "decimal";
  input.setAttribute("aria-label", cell.getAttribute("aria-label") || "");
  cell.dataset.before = input.value;
  cell.dataset.shown = cell.textContent.trim();
  cell.tabIndex = -1; // so Shift+Tab leaves the cell instead of reopening it
  cell.replaceChildren(input);
  input.focus();
  input.select();
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") input.blur();
    if (e.key === "Escape") {
      // Escape on the key field of a row that was never saved discards the draft row.
      const row = cell.closest("tr");
      if (row && !row.dataset.url && cell.dataset.field === keys(row)[0]) return row.remove();
      input.value = cell.dataset.before;
      input.blur();
    }
  });
  input.addEventListener("blur", () => closeCell(cell, input.value.trim()), { once: true });
}

async function closeCell(cell, value) {
  const row = cell.closest("[data-url], tr");
  const field = cell.dataset.field;
  const show = (text) => cell.replaceChildren(document.createTextNode(text));
  cell.tabIndex = 0;
  if (value === cell.dataset.before) return show(cell.dataset.shown);
  // While the row is being created, later cells wait for it and then save as edits, so a
  // slow network never creates the row twice.
  if (!row.dataset.url && row.creating) await row.creating;
  let url = row.dataset.url;
  let method = "PATCH";
  let body = { [field]: value === "" ? null : value };
  let created = () => {};
  if (!url) {
    // Not saved yet: cells fill a draft (kept on the row, in any order); the row is created
    // (POST) with every drafted cell once its key fields (data-key, space-separated, default
    // "item") all have a value, e.g. a purchase needs its description and its amount.
    const draft = (row.draft ||= {});
    draft[field] = value === "" ? null : value;
    show(value);
    if (!keys(row).every((k) => draft[k])) return;
    url = row.dataset.create;
    method = "POST";
    // Selects (type, who) count with their shown value even if never changed.
    for (const s of row.querySelectorAll("select[name]")) if (!(s.name in draft)) draft[s.name] = s.value || null;
    body = draft;
    row.creating = new Promise((resolve) => { created = resolve; });
  }
  show(value);
  const res = await send(url, method, body);
  const reply = await readReply(res);
  if (!res.ok) {
    delete row.creating;
    created();
    // Shown under the cell (not only as a tooltip), so it is visible on touch screens too.
    cell.classList.add("invalid");
    cell.dataset.error = failure(cell, reply, res, true);
    if (method === "PATCH") show(cell.dataset.shown);
    return;
  }
  row.querySelectorAll(".invalid").forEach((c) => { c.classList.remove("invalid"); c.removeAttribute("title"); delete c.dataset.error; });
  const data = reply.data;
  if (method === "POST") {
    row.dataset.url = url + "/" + data.id;
    delete row.draft;
    row.querySelectorAll("form.type-form:not([action])").forEach((f) => { f.action = row.dataset.url; });
    // The server may pick the type (a due date makes a bill).
    const typeSelect = row.querySelector("select[name=type]");
    if (typeSelect && data.type && [...typeSelect.options].some((o) => o.value === data.type)) typeSelect.value = data.type;
    row.removeAttribute("data-create");
    row.querySelectorAll("form[hidden]").forEach((f) => {
      f.action = row.dataset.url + (f.closest("[data-suffix]")?.dataset.suffix || "");
      f.hidden = false;
    });
    row.querySelectorAll("a.open-btn[hidden]").forEach((a) => { a.href = row.dataset.url; a.hidden = false; });
    delete row.creating;
    created();
  }
  await refreshRow(row);
}

// Re-reads the page and swaps in what the server now shows, without losing the user's place:
// the hero (totals), the pane titles (counts) and the saved row's cells (computed columns,
// defaults such as today's date, the open-link button). Whatever is being edited stays.
async function refreshRow(row) {
  const doc = await fetchPage();
  swap(document.querySelector("main .hero"), doc.querySelector("main .hero"));
  const titles = doc.querySelectorAll("main .pane-title");
  document.querySelectorAll("main .pane-title").forEach((t, i) => swap(t, titles[i]));
  const fresh = row.dataset.url && doc.querySelector(`tr[data-url="${CSS.escape(row.dataset.url)}"]`);
  if (fresh) {
    row.className = fresh.className;
    const cells = [...fresh.cells]; // copied: each swap moves a cell out of `fresh`
    [...row.cells].forEach((td, i) => swap(td, cells[i]));
  }
}

// The month filter shows its field only when the URL picked a month; otherwise just the icon.
function markMonth() {
  const picked = !!new URLSearchParams(location.search).get("month");
  document.querySelectorAll(".month-filter").forEach((f) => f.classList.toggle("open", picked));
}
markMonth();

// After a change, swap in the page's new <main> instead of reloading: the scroll position
// stays, and focus returns to the same control (matched by its form's action and method).
async function refresh(form) {
  const main = (await fetchPage()).querySelector("main");
  if (!main) return location.reload();
  const sel = form.getAttribute("action") ? `form[action="${CSS.escape(form.getAttribute("action"))}"][data-method="${form.dataset.method}"] :is(button, select)` : null;
  document.querySelector("main").replaceWith(main);
  markMonth();
  if (sel) document.querySelector(sel)?.focus({ preventScroll: true });
}

document.addEventListener("click", (e) => {
  const cell = e.target.closest(".cell");
  if (cell) return openCell(cell);
  const add = e.target.closest("[data-add-row]");
  if (add) {
    // data-add-row names the <template> holding the empty row; it goes on top of the pane's table.
    const tpl = document.getElementById(add.dataset.addRow);
    const tbody = tpl.closest(".pane").querySelector("tbody");
    // Untouched drafts from earlier clicks go away (removing them on blur would shift rows
    // under the pointer and send the click to the wrong row).
    tbody.querySelectorAll("tr[data-create]").forEach((r) => { if (!r.draft) r.remove(); });
    const row = tpl.content.firstElementChild.cloneNode(true);
    tbody.prepend(row);
    openCell(row.querySelector(`[data-field="${keys(row)[0]}"]`));
    return;
  }
  // Toolbar: the search icon expands its field; the filter icon shows the filter row.
  const search = e.target.closest("[data-toggle-search]");
  if (search) {
    const form = search.closest(".toolbar-search");
    form.classList.add("open");
    form.querySelector("input[type=search]").focus();
  }
  // Desktop browsers only open the picker from its indicator; a tap on mobile opens it natively.
  const month = e.target.closest(".month-filter:not(.open) input");
  if (month) try { month.showPicker(); } catch {}
  const filters = e.target.closest("[data-toggle-filters]");
  if (filters) {
    const row = document.getElementById(filters.getAttribute("aria-controls"));
    row.hidden = !row.hidden;
    filters.setAttribute("aria-expanded", String(!row.hidden));
  }
});
// Tabbing into a cell opens it right away, so Tab moves from field to field like a spreadsheet.
document.addEventListener("focusin", (e) => {
  if (e.target.matches?.(".cell")) openCell(e.target);
});

// Month pickers (and other [data-autosubmit] fields) apply as soon as they change. iOS fires
// no "change" when its picker's Reset clears the month, so leaving a month field applies it too.
function autosubmit(t) {
  if (!t.matches?.("[data-autosubmit]") || t.value === (t.dataset.sent ?? t.defaultValue)) return;
  t.dataset.sent = t.value;
  // On a row that is not saved yet the choice joins the row's draft instead.
  const row = t.closest("tr[data-create]");
  if (row) return void ((row.draft ||= {})[t.name] = t.value);
  if (!t.value) t.disabled = true; // a cleared month drops the filter instead of sending month=
  t.form.requestSubmit();
}
document.addEventListener("change", (e) => autosubmit(e.target));
// One-time code: keeps the digits of whatever is typed or pasted; the sixth submits it.
document.addEventListener("input", (e) => {
  const el = e.target;
  if (!el.matches("[data-otp]")) return;
  el.value = el.value.replace(/\D/g, "").slice(0, 6);
  if (el.value.length === 6) el.form.requestSubmit();
});
document.addEventListener("focusout", (e) => {
  if (e.target.type === "month") autosubmit(e.target);
  // An empty search field folds back to its icon.
  const input = e.target.closest?.(".toolbar-search input[type=search]");
  if (input && !input.value) input.closest(".toolbar-search").classList.remove("open");
});

// After a check, re-read the page and move the existing rows into the server's new order
// (done rows sink), animated so they glide instead of the page reloading.
async function syncRows(tbody, focusRow) {
  const doc = await fetchPage();
  const rows = new Map([...tbody.querySelectorAll("tr[data-url]")].map((r) => [r.dataset.url, r]));
  const fresh = [...doc.querySelectorAll("tbody tr[data-url]")].filter((f) => rows.has(f.dataset.url));
  const move = Object.hasOwn(Element.prototype, "moveBefore")
    ? (row) => tbody.moveBefore(row, null)
    : (row) => tbody.append(row);
  const update = () => {
    for (const f of fresh) {
      const row = rows.get(f.dataset.url);
      row.className = f.className;
      const cell = f.querySelector(".check-cell");
      if (cell) row.querySelector(".check-cell")?.replaceWith(cell);
      move(row);
    }
    swap(document.querySelector(".totals"), doc.querySelector(".totals"));
  };
  // Rows glide to their new place (FLIP): the real rows move inside the table, so the table
  // box clips them like any content. View transitions draw over the page instead and leak
  // out of a scrolled table on browsers without nested groups (every iOS browser).
  const before = new Map([...tbody.rows].map((r) => [r, r.getBoundingClientRect().top]));
  update();
  if (!matchMedia("(prefers-reduced-motion: reduce)").matches)
    for (const [r, top] of before) {
      const dy = top - r.getBoundingClientRect().top;
      if (dy) r.animate([{ transform: `translateY(${dy}px)` }, { transform: "none" }], { duration: 380, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" });
    }
  // Keep focus on the toggled row's check, which the update replaced.
  focusRow?.querySelector(".check")?.focus({ preventScroll: true });
}

// Two-state theme toggle: "system" or the opposite of what the system shows, stored literally.
// The inline script in <head> applies the stored value before first paint.
const meta = document.querySelector('meta[name="color-scheme"]');
const button = document.querySelector(".theme-toggle");
const systemDark = matchMedia("(prefers-color-scheme: dark)");
const system = () => (systemDark.matches ? "dark" : "light");
const rendered = () => (meta.content === "light dark" ? system() : meta.content);
const apply = (stored) => (meta.content = stored ?? "light dark");

if (button) {
  button.hidden = false;
  button.addEventListener("click", () => {
    const target = rendered() === "dark" ? "light" : "dark";
    const stored = target === system() ? null : target;
    try {
      stored ? localStorage.setItem("color-scheme", stored) : localStorage.removeItem("color-scheme");
    } catch {}
    apply(stored);
  });
}
addEventListener("storage", (e) => e.key === "color-scheme" && apply(e.newValue));
