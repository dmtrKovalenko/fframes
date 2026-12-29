const byId = id => document.getElementById(id);
const index = byId("index");
const tools = byId("tools");
const query = byId("query");
const filter = byId("filter");
const order = byId("order");
const dialog = byId("detail");
const content = byId("content");
const previous = byId("previous");
const next = byId("next");
const compact = new Intl.NumberFormat("en", {
  notation: "compact",
  maximumFractionDigits: 1,
});

function normalize(text) {
  return text.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase();
}

// The HTML is the complete film index. Without dialogs, the details still open inline.
function readFilm(element) {
  const summary = element.querySelector("summary");
  const info = element.querySelector(".info");
  const uploads = [...info.querySelectorAll(".upload")].map(
    post => post.dataset
  );
  const text = normalize(
    [summary.textContent, info.textContent, element.dataset.terms].join(" ")
  );
  if (dialog.showModal) {
    const card = document.createElement("a");
    card.className = "card";
    card.href = "#" + element.id;
    card.setAttribute("aria-haspopup", "dialog");
    card.append(...summary.childNodes);
    element.replaceChildren(card);
  }
  return {
    element,
    info,
    uploads,
    text,
    id: element.id,
    start: Number(element.dataset.start),
    end: Number(element.dataset.end),
    awarded: Boolean(info.querySelector(".award")),
    method: info.querySelector(".method").textContent,
    reach: element.querySelector(".reach"),
  };
}

const films = Array.from(index.children, readFilm);
const platforms = new Set(
  films.flatMap(film => film.uploads.map(post => post.platform))
);
const methods = new Set(films.map(film => film.method));
for (const platform of platforms)
  byId("platforms").append(new Option(platform));
for (const method of methods) byId("methods").append(new Option(method));

function matchesQuery(value) {
  if (/^#?\d{1,3}$/.test(value)) {
    const number = Number(value.replace("#", ""));
    return film => Number(film.id) === number;
  }
  const clock = value.match(/^(\d+):([0-5]\d)(?:\.(\d+))?$/);
  if (clock) {
    // Several shots can share a second. Match the interval at the precision entered.
    const digits = clock[3] || "";
    const start =
      Number(clock[1]) * 60 + Number(clock[2]) + Number("0." + digits);
    const end = start + 10 ** -digits.length;
    return film => film.start < end && film.end > start;
  }
  const words = normalize(value).split(/\s+/);
  return film => words.every(word => film.text.includes(word));
}

function matchesFilter(film) {
  const group = filter.value;
  if (!group) return true;
  if (group === "awards") return film.awarded;
  if (group === "million") {
    return film.uploads.some(post => post.views >= 1e6 || post.likes >= 1e6);
  }
  return (
    film.method === group || film.uploads.some(post => post.platform === group)
  );
}

function rankFilm(film, metric) {
  let best = -1;
  let label = "";
  for (const post of film.uploads) {
    if (platforms.has(filter.value) && post.platform !== filter.value) continue;
    const count = Number(post[metric]);
    if (count > best) {
      best = count;
      const approx = metric === "views" && "estimate" in post ? "≈" : "";
      label = approx + compact.format(count) + " " + metric;
    }
  }
  film.reach.textContent = label;
  return best;
}

let visible = films;
function updateList() {
  const search = query.value.trim();
  const matches = matchesQuery(search);
  visible = films.filter(film => matchesFilter(film) && matches(film));
  for (const film of visible) film.rank = rankFilm(film, order.value);
  if (order.value !== "number") visible.sort((a, b) => b.rank - a.rank);
  const n = visible.length;
  const belowHeading = byId("films").getBoundingClientRect().bottom < 0;
  index.replaceChildren(...visible.map(film => film.element));
  byId("count").textContent = n
    ? n + (n === 1 ? " film" : " films")
    : "No matching films";
  byId("reset").hidden = !(search || filter.value || order.value !== "number");
  if (belowHeading) byId("films").scrollIntoView();
}

tools.hidden = false;
tools.addEventListener("input", updateList);
tools.addEventListener("reset", () => requestAnimationFrame(updateList));
tools.addEventListener("submit", event => {
  event.preventDefault();
  if (visible.length === 1)
    visible[0].element.querySelector(".card, summary").click();
});

function showHash() {
  const id = location.hash.slice(1);
  const film = films.find(item => item.id === id);
  if (!film && id !== "credits") {
    if (dialog.open) dialog.close();
    return;
  }
  const focused = document.activeElement;
  const title = document.createElement("h2");
  title.id = "name";
  previous.hidden = next.hidden = !film;
  if (film) {
    const list = visible.includes(film) ? visible : films;
    const i = list.indexOf(film);
    previous.disabled = i === 0;
    next.disabled = i === list.length - 1;
    previous.dataset.id = list[i - 1]?.id || "";
    next.dataset.id = list[i + 1]?.id || "";
    const card = film.element;
    const still = card.querySelector(".still").cloneNode(true);
    still.querySelector("img").loading = "eager";
    const seconds = Math.floor(film.start);
    const time =
      Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
    byId("position").textContent = "#" + id + " · " + time;
    title.textContent = card.querySelector(".title").textContent;
    content.replaceChildren(
      still,
      title,
      card.querySelector(".by").cloneNode(true),
      film.info.cloneNode(true)
    );
  } else {
    title.textContent = "Music & credits";
    byId("position").textContent = "The Best of AI 2026";
    content.replaceChildren(
      title,
      byId("credits").querySelector(".info").cloneNode(true)
    );
  }
  if (!dialog.open) {
    dialog.showModal();
  } else if (!dialog.contains(focused) || focused.hidden || focused.disabled) {
    // Cross-links disappear on navigation, and the boundary buttons become disabled.
    title.tabIndex = -1;
    title.focus({ preventScroll: true });
  }
  dialog.scrollTop = 0;
}

function openCredit(hash) {
  if (dialog.open) history.replaceState(history.state, "", hash);
  else history.pushState({ fromIndex: true }, "", hash);
  showHash();
}

function closeCredit() {
  if (history.state?.fromIndex) history.back();
  else {
    history.replaceState(null, "", location.pathname + location.search);
    dialog.close();
  }
}

if (dialog.showModal) {
  document.addEventListener("click", event => {
    if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey)
      return;
    const hash = event.target.closest("a")?.getAttribute("href");
    if (!/^#(\d{3}|credits)$/.test(hash)) return;
    event.preventDefault();
    openCredit(hash);
  });
  for (const button of [previous, next]) {
    button.addEventListener("click", () => openCredit("#" + button.dataset.id));
  }
  byId("close").addEventListener("click", closeCredit);
  dialog.addEventListener("cancel", event => {
    event.preventDefault();
    closeCredit();
  });
  dialog.addEventListener("click", event => {
    if (event.target === dialog) closeCredit();
  });
  window.addEventListener("hashchange", showHash);
  window.addEventListener("pageshow", showHash);
}

document.addEventListener("keydown", event => {
  if (event.altKey || event.ctrlKey || event.metaKey) return;
  if (dialog.open) {
    if (event.key === "ArrowLeft" && !previous.hidden) previous.click();
    if (event.key === "ArrowRight" && !next.hidden) next.click();
  } else if (event.key === "/" && event.target !== query) {
    event.preventDefault();
    query.focus();
  }
});
if (query.value || filter.value || order.value !== "number") updateList();
