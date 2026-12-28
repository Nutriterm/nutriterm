// This is a rendering preference only. The same pages, account checks and
// server actions serve both the browser and the installed views.
const tracking = new Set(["/app/diary", "/app/nutrients", "/app/trends", "/app/profile"]);

export function desktopHref(href: string): string {
  const [path, hash] = href.split("#", 2);
  const [route, query] = path.split("?", 2);
  if (!tracking.has(route)) return href;
  const params = new URLSearchParams(query);
  params.set("desktop", "1");
  return route + "?" + params + (hash == null ? "" : "#" + hash);
}
