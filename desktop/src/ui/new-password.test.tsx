/**
 * The one password form, in its two shapes.
 *
 * On the Account page it asks for the current password. On the forced screen
 * it asks for the temporary one — unless that was typed at the door a moment
 * ago, in which case it is handed over (`holdTemporary`) and not asked for
 * twice. Rendered to a string, so this is what the form draws before anybody
 * types; the change itself is the server's and is exercised end to end.
 */
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { NewPassword, holdTemporary } from "./NewPassword";

const draw = (el: React.ReactElement) =>
  renderToStaticMarkup(<QueryClientProvider client={new QueryClient()}>{el}</QueryClientProvider>);

describe("the password form", () => {
  it("asks for the current password on the Account page", () => {
    const html = draw(<NewPassword serverId="s_account" />);
    expect(html).toContain("Current password");
    expect(html).toContain("New password, again");
    expect(html).toContain("Change password");
    expect(html).not.toContain("Temporary password");
  });

  it("asks for the temporary password when it was not just typed", () => {
    const html = draw(<NewPassword serverId="s_reset_mid_session" temporary />);
    expect(html).toContain("Temporary password");
    expect(html).toContain("Choose this password");
    expect(html).not.toContain("Current password");
  });

  it("does not ask for it twice right after signing in with it", () => {
    holdTemporary("s_just_signed_in", "temp-admin");
    const html = draw(<NewPassword serverId="s_just_signed_in" temporary />);
    expect(html).not.toContain("Temporary password");
    expect(html).toContain("New password");
    expect(html).toContain("New password, again");
    // Held for the request, never drawn.
    expect(html).not.toContain("temp-admin");
  });

  it("keeps what is held to the server it was typed for", () => {
    holdTemporary("s_one", "temp-one");
    expect(draw(<NewPassword serverId="s_other" temporary />)).toContain("Temporary password");
  });
});
