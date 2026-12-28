// A custom Tauri scheme can have an opaque origin in WebKit. A pair of
// "null" origins does not establish that two URLs point at this webview.
type AppLocation = Pick<Location, "protocol" | "hostname" | "port">;

export const latestRelease = "https://github.com/Nutriterm/nutriterm/releases/latest";
export const assistantGuide = "https://github.com/Nutriterm/nutriterm/blob/main/docs/assistants.md";

export function sameApp(url: URL, here: AppLocation = location) {
  return ["tauri:", "https:", "http:"].includes(url.protocol) &&
    url.protocol === here.protocol && url.hostname === here.hostname &&
    !url.username && !url.password && url.port === here.port;
}

export function sameDocument(url: URL, here: AppLocation & Pick<Location, "pathname"> = location) {
  // macOS WebKit reports "/" for location.pathname at tauri://localhost
  // while the URL parser gives a query-only link an empty pathname.
  return sameApp(url, here) && (url.pathname || "/") === (here.pathname || "/");
}
