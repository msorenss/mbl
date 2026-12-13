import client from "../api/client";

/** Asks MBL for the provider's sign-in address and sends the browser there. */
export async function startSso(
  provider: string,
  options: { next?: string; link?: boolean; invite?: string } = {},
) {
  const res = await client
    .POST("/api/v1/auth/oidc/{id}/start", {
      params: { path: { id: provider } },
      body: {
        next: options.next ?? "/",
        link: options.link ?? false,
        ...(options.invite ? { invite: options.invite } : {}),
      },
    })
    .catch(() => undefined);
  if (!res?.data) {
    const message = (res?.error as { error?: { message?: string } } | undefined)?.error?.message;
    return message?.replace(/^[a-z_ ]+:\s*/, "") || "Could not reach the sign-in provider.";
  }
  window.location.assign(res.data.url);
  return null;
}

/** What a `sso_error` key in the address means, in words for the person signing in. */
export function ssoErrorText(reason: string | null): string | null {
  switch (reason) {
    case null:
    case "":
      return null;
    case "no_account":
      return "No MBL account is linked to that sign-in. Sign in with your password once and link it under Account & security, or ask an administrator to allow new accounts.";
    case "not_allowed":
      return "Your account at the sign-in provider is not in a group that may use MBL. Ask an administrator.";
    case "denied":
      return "The sign-in was cancelled at the provider.";
    case "expired":
      return "The sign-in took too long or was already used. Try again.";
    case "browser":
      return "The sign-in was finished in another browser than the one that started it (or cookies are blocked). Try again in one browser.";
    case "taken":
      return "That account at the sign-in provider is already linked to another MBL account.";
    case "invite":
      return "This invitation was used up while you were signing in. Ask for a new one.";
    case "disabled":
      return "This sign-in provider has been turned off.";
    case "token":
    case "provider":
      return "The sign-in provider's answer could not be accepted. An administrator can see why in MBL's log (Diagnostic logs, target mbl::oidc).";
    default:
      return "Signing in with the provider failed. Try again.";
  }
}
