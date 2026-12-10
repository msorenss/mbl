import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import PlayerXRay from "./PlayerXRay";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const flush = () => new Promise((r) => setTimeout(r, 0));

it("shows the actors, the chapter, the line on screen and what is in the picture", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/items/{id}")
      return {
        data: {
          people: [
            {
              id: 41,
              name: "Joel Edgerton",
              role: "actor",
              character: "Jason Dessen",
              photo: true,
            },
            { id: 42, name: "Jakob Verbruggen", role: "director", photo: false },
          ],
        },
      };
    return {
      data: {
        currentChapter: "The box",
        currentSubtitleCue: "Are you happy with your life?",
        scene: { objects: ["person", "chair"], description: "Two people talk in a bar." },
      },
    };
  }) as never);
  const close = vi.fn();
  dispose = render(
    () => <PlayerXRay itemId={3} sessionId={() => "abc"} onClose={close} />,
    document.body,
  );
  await flush();
  await flush();
  const text = document.body.textContent ?? "";
  expect(text).toContain("Joel Edgerton");
  expect(text).toContain("Jason Dessen");
  expect(text).not.toContain("Jakob Verbruggen");
  // Photos come from MBL, sized, not from TMDB.
  expect(document.querySelector("img.mbl-xray-face")?.getAttribute("src")).toBe(
    "/api/v1/people/41/photo?w=96",
  );
  expect(text).toContain("The box");
  expect(text).toContain("Are you happy with your life?");
  expect(text).toContain("person, chair");
  expect(text).toContain("Two people talk in a bar.");
  (document.querySelector("button[aria-label='Close X-Ray']") as HTMLButtonElement).click();
  expect(close).toHaveBeenCalled();
});

it("says so when the playback has no scene details", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/items/{id}" ? { data: { people: [] } } : { data: undefined }) as never);
  dispose = render(
    () => <PlayerXRay itemId={3} sessionId={() => "abc"} onClose={() => {}} />,
    document.body,
  );
  await flush();
  await flush();
  const text = document.body.textContent ?? "";
  expect(text).toContain("Scene details are not available");
  expect(text).toContain("No cast listed.");
});
