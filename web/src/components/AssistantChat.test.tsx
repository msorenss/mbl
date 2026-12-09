import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import AssistantChat, { sseParser } from "./AssistantChat";

const playItem = vi.fn();
vi.mock("../context/PlayerContext", () => ({ usePlayer: () => ({ playItem }) }));
// jsdom has no canvas: a picture becomes fixed JPEG data.
vi.mock("../utils/assistantImages", async (original) => ({
  ...(await original<typeof import("../utils/assistantImages")>()),
  toChatPicture: async (file: Blob) => {
    if (!file.type.startsWith("image/")) throw new Error();
    return { mediaType: "image/jpeg", data: "AAAA", preview: "data:image/jpeg;base64,AAAA" };
  },
}));
vi.mock("@solidjs/router", () => ({
  A: (props: { href: string; children: unknown; onClick?: () => void }) => {
    const a = document.createElement("a");
    a.href = props.href;
    a.textContent = String(props.children);
    return a;
  },
}));

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});

const flush = () => new Promise((r) => setTimeout(r, 0));

function sse(...chunks: string[]) {
  const encoder = new TextEncoder();
  return new ReadableStream<Uint8Array>({
    start(controller) {
      for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
      controller.close();
    },
  });
}

it("parses events split across chunks", () => {
  const seen: [string, unknown][] = [];
  const feed = sseParser((name, data) => seen.push([name, data]));
  feed('event: delta\ndata: {"te');
  feed('xt":"Hi"}\n\n: keep-alive\n\nevent: done\r\ndata: {"ok":true}\r\n\r\n');
  expect(seen).toEqual([
    ["delta", { text: "Hi" }],
    ["done", { ok: true }],
  ]);
});

it("stays hidden while the assistant is off", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { available: false },
    response: new Response(),
  } as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  expect(document.querySelector("button")).toBeNull();
});

it("streams the answer and keeps the conversation", async () => {
  const get = vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/assistant/status")
      return { data: { available: true }, response: new Response() };
    return {
      data: [{ id: 7, title: "Anything with Al Pacino?", createdAt: 1, updatedAt: 2 }],
      response: new Response(),
    };
  }) as never);
  const post = vi.spyOn(client, "POST").mockImplementation((async () => ({
    data: sse(
      'event: conversation\ndata: {"id":7,"title":"Anything with Al Pacino?"}\n\n',
      'event: delta\ndata: {"text":"Heat (1995) "}\n\n',
      'event: delta\ndata: {"text":"is in your library."}\n\n',
      'event: done\ndata: {"message":{"id":2,"role":"assistant","content":"Heat (1995) is in your library.","items":[{"id":3,"title":"Heat","kind":"movie","year":1995},{"id":8,"title":"Dark Matter","kind":"show"}]},"tools":["find_by_person"]}\n\n',
    ),
    response: new Response(null, { status: 200 }),
  })) as never);

  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  const toggle = document.querySelector("button[aria-label='Assistant']") as HTMLButtonElement;
  toggle.click();
  await flush();
  expect(get).toHaveBeenCalledWith("/api/v1/assistant/conversations");
  expect(document.body.textContent).toContain("Ask about your library");

  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  box.value = "Anything with Al Pacino?";
  box.dispatchEvent(new InputEvent("input", { bubbles: true }));
  document.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await flush();
  await flush();
  expect(post).toHaveBeenCalledWith(
    "/api/v1/assistant/chat",
    expect.objectContaining({
      body: { conversationId: undefined, text: "Anything with Al Pacino?" },
      parseAs: "stream",
    }),
  );
  expect(document.body.textContent).toContain("Heat (1995) is in your library.");
  expect(box.value).toBe("");
  // The conversation continues with the id the server gave.
  expect((document.querySelector("select") as HTMLSelectElement).value).toBe("7");
  // Titles the answer names link to their page; playable ones can start at once.
  const titles = document.querySelector("ul[aria-label='Titles in your library']");
  expect(titles?.textContent).toContain("Heat (1995)");
  expect([...(titles?.querySelectorAll("a") ?? [])].map((a) => a.getAttribute("href"))).toEqual([
    "/item/3",
    "/item/8",
  ]);
  const play = [...(titles?.querySelectorAll("button") ?? [])];
  expect(play).toHaveLength(1);
  play[0].click();
  expect(playItem).toHaveBeenCalledWith({ itemId: 3, title: "Heat" });
  // Playing closes the panel.
  expect(document.querySelector("section[aria-label='Assistant']")).toBeNull();
});

it("shows why the assistant could not answer", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/assistant/status"
      ? { data: { available: true }, response: new Response() }
      : { data: [], response: new Response() }) as never);
  vi.spyOn(client, "POST").mockImplementation((async () => ({
    data: sse(
      'event: conversation\ndata: {"id":1,"title":"x"}\n\n',
      'event: error\ndata: {"message":"The API key was rejected (401 Unauthorized)"}\n\n',
    ),
    response: new Response(null, { status: 200 }),
  })) as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  (document.querySelector("button[aria-label='Assistant']") as HTMLButtonElement).click();
  await flush();
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  box.value = "Hello";
  box.dispatchEvent(new InputEvent("input", { bubbles: true }));
  document.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await flush();
  await flush();
  expect(document.body.textContent).toContain("The API key was rejected");
});

it("takes a question from the command palette", async () => {
  const { askAssistant } = await import("../utils/assistantBridge");
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/assistant/status"
      ? { data: { available: true }, response: new Response() }
      : { data: [], response: new Response() }) as never);
  const post = vi.spyOn(client, "POST").mockImplementation((async () => ({
    data: sse(
      'event: conversation\ndata: {"id":4,"title":"Something funny"}\n\n',
      'event: done\ndata: {"message":{"id":2,"role":"assistant","content":"Try a comedy.","items":[]},"tools":[]}\n\n',
    ),
    response: new Response(null, { status: 200 }),
  })) as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  askAssistant("Something funny");
  await flush();
  await flush();
  expect(post).toHaveBeenCalledWith(
    "/api/v1/assistant/chat",
    expect.objectContaining({ body: { conversationId: undefined, text: "Something funny" } }),
  );
  expect(document.querySelector("section[aria-label='Assistant']")).not.toBeNull();
  expect(document.body.textContent).toContain("Try a comedy.");
});

it("starts a title here when the assistant was asked to play it", async () => {
  playItem.mockClear();
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/assistant/status"
      ? { data: { available: true }, response: new Response() }
      : { data: [], response: new Response() }) as never);
  vi.spyOn(client, "POST").mockImplementation((async () => ({
    data: sse(
      'event: conversation\ndata: {"id":5,"title":"Start How to Build the Box"}\n\n',
      'event: done\ndata: {"message":{"id":2,"role":"assistant","content":"Starting it now.","items":[]},"tools":["play_here"],"play":{"id":3,"title":"How to Build the Box","kind":"episode"}}\n\n',
    ),
    response: new Response(null, { status: 200 }),
  })) as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  (document.querySelector("button[aria-label='Assistant']") as HTMLButtonElement).click();
  await flush();
  const box = document.querySelector("textarea") as HTMLTextAreaElement;
  box.value = "Start How to Build the Box";
  box.dispatchEvent(new InputEvent("input", { bubbles: true }));
  document.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await flush();
  await flush();
  expect(playItem).toHaveBeenCalledWith({ itemId: 3, title: "How to Build the Box" });
  expect(document.querySelector("section[aria-label='Assistant']")).toBeNull();
});

it("sends pictures when the server's assistant can look at them", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/assistant/status"
      ? { data: { available: true, images: true }, response: new Response() }
      : { data: [], response: new Response() }) as never);
  const post = vi.spyOn(client, "POST").mockImplementation((async () => ({
    data: sse(
      'event: conversation\ndata: {"id":4,"title":"What is in this picture?"}\n\n',
      'event: done\ndata: {"message":{"id":2,"role":"assistant","content":"A cat on a sofa."}}\n\n',
    ),
    response: new Response(null, { status: 200 }),
  })) as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  (document.querySelector("button[aria-label='Assistant']") as HTMLButtonElement).click();
  await flush();

  const picker = document.querySelector("input[type='file']") as HTMLInputElement;
  expect(picker.accept).toBe("image/*");
  const file = new File(["x"], "cat.png", { type: "image/png" });
  Object.defineProperty(picker, "files", { value: [file], configurable: true });
  picker.dispatchEvent(new Event("change", { bubbles: true }));
  await flush();
  expect(document.querySelector("img[alt='Attachment 1']")).not.toBeNull();

  // A picture alone can be sent; it asks what is in it.
  const send = [...document.querySelectorAll("button[type='submit']")][0] as HTMLButtonElement;
  expect(send.disabled).toBe(false);
  document.querySelector("form")?.dispatchEvent(new Event("submit", { cancelable: true }));
  await flush();
  await flush();
  expect(post).toHaveBeenCalledWith(
    "/api/v1/assistant/chat",
    expect.objectContaining({
      body: {
        conversationId: undefined,
        text: "What is in this picture?",
        images: [{ mediaType: "image/jpeg", data: "AAAA" }],
      },
    }),
  );
  expect(document.body.textContent).toContain("A cat on a sofa.");
  expect(document.querySelector("img[alt='Sent with the question']")).not.toBeNull();
  expect(document.querySelector("img[alt='Attachment 1']")).toBeNull();
});

it("offers no pictures when the assistant cannot look at them", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) =>
    path === "/api/v1/assistant/status"
      ? { data: { available: true, images: false }, response: new Response() }
      : { data: [], response: new Response() }) as never);
  dispose = render(() => createComponent(AssistantChat, {}), document.body);
  await flush();
  (document.querySelector("button[aria-label='Assistant']") as HTMLButtonElement).click();
  await flush();
  expect(document.querySelector("button[aria-label='Add a picture']")).toBeNull();
  expect(document.querySelector("input[type='file']")).toBeNull();
});
