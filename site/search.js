// All of the manual's text is above: the search needs no server.
const field = document.querySelector(".contents input"), found = document.querySelector(".found"), chapters = document.querySelector(".contents nav");
field.addEventListener("input", () => {
  const words = field.value.toLowerCase().split(/\s+/).filter(Boolean);
  found.hidden = !words.length; chapters.hidden = !!words.length; found.replaceChildren();
  if (!words.length) return;
  const points = s => words.every(w => (s.chapter + " " + s.text).toLowerCase().includes(w)) ? 1 + words.filter(w => s.head.toLowerCase().includes(w)).length * 2 + words.filter(w => s.chapter.toLowerCase().includes(w)).length : 0;
  const hits = index.map(s => [points(s), s]).filter(h => h[0]).sort((a, b) => b[0] - a[0]).slice(0, 12);
  for (const [, s] of hits) {
    const li = document.createElement("li"), a = document.createElement("a");
    a.href = s.url; a.textContent = s.head ? s.chapter + ": " + s.head : s.chapter; li.append(a); found.append(li);
  }
  if (!hits.length) found.textContent = "Nothing found";
});
if (matchMedia("(max-width: 52rem)").matches) document.querySelector(".contents").open = false;
