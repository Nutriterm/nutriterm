import { localIsoDate, shiftIsoDate } from "@/lib/iso-date";
import { fillToday, local, historyRows, readDay, readFoods } from "./diary";
import { sameApp } from "./locations";

// A closed set of read operations. No fallback to the network.
async function read(url: URL, init?: RequestInit): Promise<unknown> {
  const params = url.searchParams;
  switch (url.pathname) {
    case "/api/diary/day": {
      const date = params.get("date")!;
      if (date === localIsoDate(new Date())) await fillToday(date);
      return (await readDay(date)).day;
    }
    case "/api/diary/dates":
      return { dates: await local<string[]>("dates", params.get("from"), params.get("to")) };
    case "/app/trends/history": {
      const view = new Headers(init?.headers).get("X-Trends-View")!;
      return historyRows(shiftIsoDate(view, -Number(params.get("offset"))), Number(params.get("days")),
        params.get("nutrients")?.split(","));
    }
    case "/api/catalog/search":
      return { results: await local("search", params.get("q"), Number(params.get("limit") || 20)) };
    case "/api/catalog/foods":
      return { foods: await readFoods((params.get("ids") || "").split(",").map(Number)) };
    default:
      if (/^\/api\/catalog\/food\/-?\d+$/.test(url.pathname)) {
        const [food] = await readFoods([Number(url.pathname.split("/").at(-1))]);
        if (food) return food;
      }
      throw Error("No such local read.");
  }
}

export async function fetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = input instanceof Request ? input : null;
  const signal = init?.signal ?? request?.signal;
  const method = init?.method ?? request?.method ?? "GET";
  const url = new URL(request?.url ?? String(input), location.href);
  if (method !== "GET" || !sameApp(url)) throw Error("Only local reads are available.");
  signal?.throwIfAborted();
  const data = await read(url, init);
  signal?.throwIfAborted();
  return Response.json(data);
}
