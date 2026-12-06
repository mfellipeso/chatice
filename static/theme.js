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
