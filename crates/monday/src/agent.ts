// UI SDK's agent bridge, inside this page only. Nothing registers it with a
// browser, a model or a server, and it may only search and open meetings.
import { createAgent } from "@ui-sdk/react/agent";

export const searchLabel = "Search meetings";
export const libraryLabel = "Meeting library";

// Made before the page renders, so it hears every component.
const agent = createAgent({
  allow: ({ label, action }) => action === "setValue" && (label === searchLabel || label === libraryLabel),
});

/** Searches, then opens the first result, through the same components a person uses. */
export async function openBestMatch(query: string) {
  const search = await agent.act({ steps: [{ ref: searchLabel, action: "setValue", args: [query] }] });
  if (!search.ok) throw new Error("The search could not be set.");
  await resultsFor(query);
  const lists = await agent.query({ within: libraryLabel });
  if ("error" in lists) throw new Error(lists.error);
  const best = lists[0]?.items?.[0];
  if (!best) throw new Error("No meetings match.");
  const open = await agent.act({ steps: [{ ref: libraryLabel, action: "setValue", args: [best.value] }] });
  if (!open.ok) throw new Error("The meeting could not be opened.");
  return best.label;
}

/** Waits until the library shows the results for `query`. */
async function resultsFor(query: string) {
  const deadline = performance.now() + 3000;
  const shown = query.trim();
  while (document.querySelector<HTMLElement>("[data-results-for]")?.dataset.resultsFor !== shown) {
    if (performance.now() > deadline) throw new Error("The search took too long.");
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}
