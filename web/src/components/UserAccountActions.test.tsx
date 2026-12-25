import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import UserAccountActions from "./UserAccountActions";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((r) => setTimeout(r, 0));

it("creates a one-time link and turns off 2FA after confirming", async () => {
  const post = vi.spyOn(client, "POST").mockImplementation((async (path: string) => {
    if (path.endsWith("/password-reset"))
      return { data: { code: "abc123", expiresAt: 1 }, response: new Response() };
    return { response: new Response(null, { status: 204 }) };
  }) as never);
  vi.spyOn(window, "confirm").mockReturnValue(true);
  const changed = vi.fn();
  dispose = render(
    () => (
      <UserAccountActions user={{ id: 7, username: "anna", twoFactor: true }} onChanged={changed} />
    ),
    document.body,
  );
  const button = (text: string) =>
    [...document.querySelectorAll("button")].find(
      (b) => b.textContent === text,
    ) as HTMLButtonElement;
  button("Turn off 2FA").click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/users/{id}/totp/disable", {
    params: { path: { id: 7 } },
  });
  button("Reset password").click();
  await tick();
  const submit = [...document.querySelectorAll("button")].filter(
    (b) => b.textContent === "Reset password",
  )[1];
  submit.click();
  await tick();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/users/{id}/password-reset", {
    params: { path: { id: 7 } },
    body: {},
  });
  expect(document.body.textContent).toContain(`${window.location.origin}/reset/abc123`);
  expect(changed).toHaveBeenCalled();
});

it("signs someone out everywhere only after confirming", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ data: { sessionsEnded: 2 }, response: new Response() } as never);
  const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
  const alert = vi.spyOn(window, "alert").mockImplementation(() => {});
  dispose = render(
    () => <UserAccountActions user={{ id: 7, username: "anna" }} onChanged={() => {}} />,
    document.body,
  );
  const button = [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === "Sign out everywhere",
  ) as HTMLButtonElement;
  button.click();
  await tick();
  expect(post).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  button.click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/users/{id}/sign-out", {
    params: { path: { id: 7 } },
  });
  expect(alert).toHaveBeenCalledWith("anna is signed out on every device.");
});
