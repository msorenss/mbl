import { MemoryRouter, Route } from "@solidjs/router";
import { render } from "solid-js/web";
import { expect, it, vi } from "vitest";
import Statistics from "./Statistics";

const count = { plays: 1, playedMs: 60_000 };
vi.mock("../context/AuthContext", () => ({
  useAuth: () => ({ user: () => ({ isAdmin: false }) }),
}));
vi.mock("../api/client", () => ({
  default: {
    GET: vi.fn(async () => ({
      data: {
        days: 30,
        userId: 1,
        totals: { ...count, titles: 1, users: 1 },
        perDay: [],
        perHour: Array(24).fill(0),
        perWeekday: Array(7).fill(0),
        topTitles: [],
        topOnline: [
          {
            ...count,
            title: "Waterloo",
            parentTitle: "ABBA",
            kind: "song",
            site: "youtube.com",
            users: 1,
          },
        ],
        topUsers: [],
        devices: [],
        methods: [],
        reasons: [],
        networks: [],
        recent: [],
        recentOnline: [
          {
            id: 1,
            userId: 1,
            userName: "anna",
            title: "Waterloo",
            parentTitle: "ABBA",
            kind: "song",
            site: "youtube.com",
            startedAt: 1,
            playedMs: 60_000,
            method: "directStream",
          },
        ],
      },
    })),
  },
}));

it("shows what was played in WebTV with its site and without a link", async () => {
  const root = document.createElement("div");
  const dispose = render(
    () => (
      <MemoryRouter>
        <Route path="/" component={Statistics} />
      </MemoryRouter>
    ),
    root,
  );
  await vi.waitFor(() => expect(root.querySelector("tbody tr")).not.toBeNull());
  // Among the most watched and among the latest plays.
  expect(root.textContent?.split("ABBA · Waterloo (youtube.com)")).toHaveLength(3);
  expect(root.querySelector("a[href^='/item/']")).toBeNull();
  dispose();
});
