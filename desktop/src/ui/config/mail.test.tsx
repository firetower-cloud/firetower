/**
 * The Mail pane draws every state the drawing names, with the copy it names.
 *
 * Four, and the two that matter are the ones a happy-path test would skip.
 * **Nothing configured** must not offer a control that cannot work, and
 * **set in the environment** must show the field locked with the variable
 * named rather than hiding it — a value an operator owns and set somewhere
 * else, hidden, is a pane that lies about what the deployment is doing.
 *
 * The strings are asserted as strings on purpose. They are the approved
 * prototype's copy table, QA compares them character by character, and a
 * component that drew the right shape with reworded copy would pass a test
 * written against the shape alone.
 *
 * `renderToStaticMarkup` with a seeded cache — no jsdom, no network, which is
 * `deployment-telemetry.test.tsx`'s harness and its limits: a read that
 * *failed* cannot be produced here, because a static render performs no fetch.
 */
import { describe, expect, it } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { getMeQueryKey } from "~/api/generated/auth/auth";
import { getMailSettingsQueryKey } from "~/api/generated/mail/mail";
import type { MailSettings } from "~/api/generated/model";
import { Mail } from "./Mail";

/** A signed-in administrator with an address, which is who sees this. */
const me = {
  user: {
    id: "u_1",
    orgId: "o_1",
    username: "dan",
    slug: "dan",
    email: "dan@westlabs.com",
    role: "admin",
    mustChangePassword: false,
    disabled: false,
  },
  organization: { id: "o_1", name: "Westlabs", createdAt: "2026-01-01T00:00:00Z" },
};

const nothing: MailSettings = {
  available: false,
  provenBy: null,
  hasSecret: false,
  security: "starttls",
  locked: [],
};

/* A relay somebody has configured *and* tested. `provenBy` is why the server
   will rely on it — `test` here, `environment` on a deployment configured by
   its container. The pane draws no control that depends on it, so it is here
   for completeness rather than asserted on. */
const configured: MailSettings = {
  available: true,
  provenBy: "test",
  host: "smtp.postmarkapp.com",
  port: 587,
  security: "starttls",
  username: "westlabs",
  hasSecret: true,
  from: "Westlabs Firetower <no-reply@westlabs.com>",
  publicUrl: "https://ft-e1.tail9c2b.ts.net",
  locked: [],
};

/** The same deployment, with its mail path set where the container starts. */
const fromTheEnvironment: MailSettings = {
  ...configured,
  provenBy: "environment",
  locked: [
    { field: "host", by: "FIRETOWER_SMTP_URL" },
    { field: "port", by: "FIRETOWER_SMTP_URL" },
    { field: "security", by: "FIRETOWER_SMTP_URL" },
    { field: "username", by: "FIRETOWER_SMTP_URL" },
    { field: "secret", by: "FIRETOWER_SMTP_URL" },
    { field: "from", by: "FIRETOWER_MAIL_FROM" },
  ],
};

/**
 * **The default `docker compose` stack**, and the state this pane got wrong.
 *
 * `compose.yaml` sets `FIRETOWER_PUBLIC_URL` on every stack it brings up, so
 * one field is locked on a deployment with no mail configured at all. That is
 * not a mail path and must not read as one: keyed on `locked.length > 0`, this
 * pane told every such deployment that the container had supplied its mail
 * settings and that editing was somewhere else, and `pane-mail-empty` and
 * `pane-mail-set` became unreachable on any stack anybody actually runs.
 */
const onlyThePublicUrlIsSet: MailSettings = {
  ...nothing,
  publicUrl: "http://localhost:4400",
  locked: [{ field: "publicUrl", by: "FIRETOWER_PUBLIC_URL" }],
};

function draw(settings?: MailSettings): string {
  const cache = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnMount: false } },
  });
  cache.setQueryData(getMeQueryKey(), me);
  // Nothing seeded is the read that has not landed, which is a state of its
  // own and the one a form drawn over a default cannot express.
  if (settings) cache.setQueryData(getMailSettingsQueryKey(), settings);
  return renderToStaticMarkup(
    <QueryClientProvider client={cache}>
      <Mail />
    </QueryClientProvider>,
  );
}

describe("a deployment whose only locked field is the public address", () => {
  /**
   * **It has no mail, and says so.** The empty state is reachable on the
   * stacks people run rather than only on one with no environment at all.
   */
  it("draws the empty state rather than the environment one", () => {
    const html = draw(onlyThePublicUrlIsSet);
    expect(html).toContain('data-testid="pane-mail-empty"');
    expect(html).not.toContain('data-testid="pane-mail-env"');
    expect(html).toContain("No mail configured");
  });

  /**
   * And none of the three sentences that were false: the container supplied
   * nothing, the values are empty, and editing works right here.
   */
  it("does not claim the container supplied the mail path", () => {
    const html = draw(onlyThePublicUrlIsSet);
    expect(html).not.toContain("This deployment sets its mail path in the environment");
    expect(html).not.toContain("Testing still works. Only editing is somewhere else.");
  });

  /**
   * Once a relay is configured here, it is the ordinary configured state —
   * still not the environment one, even with the public address locked.
   */
  it("draws the configured state once somebody fills it in", () => {
    const html = draw({
      ...configured,
      locked: [{ field: "publicUrl", by: "FIRETOWER_PUBLIC_URL" }],
    });
    expect(html).toContain('data-testid="pane-mail-set"');
    expect(html).not.toContain('data-testid="pane-mail-env"');
    // The one field that *is* locked still says where it comes from.
    expect(html).toContain("FIRETOWER_PUBLIC_URL");
  });

  /** And a relay the container really did supply is still the env state. */
  it("still draws the environment state when the relay is the container's", () => {
    const html = draw(fromTheEnvironment);
    expect(html).toContain('data-testid="pane-mail-env"');
    expect(html).toContain("This deployment sets its mail path in the environment");
  });
});

describe("the Mail pane", () => {
  it("says what the section is, whatever state it is in", () => {
    for (const state of [nothing, configured, fromTheEnvironment]) {
      expect(draw(state)).toContain("How this Firetower sends sign-in codes and invitations.");
    }
  });

  /* A3's client half: the row answers set or not set, and there is no field
     for a value nothing can read back. */
  it("draws the password as a state with a Replace, never as an editable field", () => {
    const html = draw(configured);
    expect(html).toContain(
      "Stored in the vault and never read back. This row can only say whether there is one.",
    );
    expect(html).toContain("Replace");
    expect(html).not.toContain('type="password"');
  });

  describe("nothing configured", () => {
    const html = draw(nothing);

    it("is the named state", () => {
      expect(html).toContain('data-testid="pane-mail-empty"');
    });

    /**
     * **It does not offer a toggle that cannot work.** It says what is
     * unavailable and what happens instead — an invitation falls back to the
     * temporary-password handoff, which is the fact an administrator about to
     * add somebody actually needs.
     */
    it("says what is unavailable and what happens instead", () => {
      expect(html).toContain("No mail configured");
      expect(html).toContain(
        "Sign-in codes and invitations both need a way to send. Until this is set, signing in with a code is unavailable and an invitation falls back to a temporary password you hand over yourself.",
      );
      expect(html).toContain("Set up mail");
    });

    /* No form, and no test button, over a relay that does not exist. */
    it("draws no form and nothing to test", () => {
      expect(html).not.toContain('data-testid="pane-mail-set"');
      expect(html).not.toContain("Send a test");
      expect(html).not.toContain("Takes effect at once");
    });
  });

  describe("configured", () => {
    const html = draw(configured);

    it("is the named state, with the values the server holds", () => {
      expect(html).toContain('data-testid="pane-mail-set"');
      expect(html).toContain("smtp.postmarkapp.com");
      expect(html).toContain("587");
      expect(html).toContain("Westlabs Firetower &lt;no-reply@westlabs.com&gt;");
      expect(html).toContain("https://ft-e1.tail9c2b.ts.net");
    });

    it("carries the hints that say what each field costs", () => {
      expect(html).toContain(
        "Host and port. Most providers want 587 with STARTTLS, or 465 with TLS.",
      );
      expect(html).toContain(
        "None sends your credentials in the clear. Only reasonable on a host you control.",
      );
      expect(html).toContain("The name and address people will see, and reply to.");
      expect(html).toContain(
        "Every link in every message is built from this and never from the address a request arrived on.",
      );
      expect(html).toContain("Takes effect at once. No restart.");
    });

    it("offers a test, and names the mailbox it goes to", () => {
      expect(html).toContain("Test it");
      expect(html).toContain("Sends one message to you and reports exactly what the server said.");
      expect(html).toContain("Send a test to dan@westlabs.com");
    });

    /* The lock note belongs to a deployment that has one, and saying it here
       would be describing a state this one is not in. */
    it("says nothing about the environment", () => {
      expect(html).not.toContain("FIRETOWER_SMTP_URL");
      expect(html).not.toContain('data-testid="pane-mail-env"');
      expect(html).not.toContain("This deployment sets its mail path in the environment");
    });
  });

  /**
   * A5's client half, and the deliberate exception to absent-never-greyed.
   *
   * A capability somebody may not have is absent — a hosted tenant never sees
   * this pane at all. A value they own but set somewhere else is shown,
   * locked, and says where.
   */
  describe("set in the environment", () => {
    const html = draw(fromTheEnvironment);

    it("is the named state, and says the values came from the container", () => {
      expect(html).toContain('data-testid="pane-mail-env"');
      expect(html).toContain("lockfld");
      expect(html).toContain(
        "This deployment sets its mail path in the environment. The values below are what the container was started with. Change them where they are set and restart.",
      );
    });

    it("names the variable that took each field", () => {
      expect(html).toContain("FIRETOWER_SMTP_URL");
      expect(html).toContain("FIRETOWER_MAIL_FROM");
      expect(html).toContain("Inside <span class=\"src\">FIRETOWER_SMTP_URL</span>, and not shown");
      // Host and port as one value, which is how the drawing shows a locked
      // relay.
      expect(html).toContain("smtp.postmarkapp.com:587");
    });

    /**
     * **The lock paints the locked fields and nothing else.**
     *
     * `lockfld` on the form would paint every `.box` inside it, so the fields
     * somebody can still type in would look like the ones they cannot — and
     * that is not an edge case: `compose.yaml` sets `FIRETOWER_PUBLIC_URL` on
     * every stack it brings up, so one locked field beside five editable ones
     * is the ordinary shape.
     */
    it("puts the lock on the locked fields rather than on the form", () => {
      expect(html).not.toContain('class="form lockfld"');
      expect(html).toContain('class="fld lockfld"');
      // The From address is locked here and the public address is not, so the
      // two have to draw differently.
      const locked = html.split('class="fld lockfld"').length - 1;
      expect(locked).toBe(3);
    });

    /* Shown, not hidden — and still only ever *set*. */
    it("still says only whether there is a password", () => {
      expect(html).toContain("Set");
      expect(html).not.toContain("Replace");
    });

    it("keeps the test working, and says editing is elsewhere", () => {
      expect(html).toContain("Send a test to dan@westlabs.com");
      expect(html).toContain("Testing still works. Only editing is somewhere else.");
    });

    /* A field the environment did not take is still this administrator's, so
       the Save control survives. */
    it("still offers Save for the fields it did not take", () => {
      expect(html).toContain("Save");
      expect(html).toContain("Public address");
    });
  });

  /**
   * A form drawn over a read that has not landed is a form that would save a
   * guess, which is `Telemetry`'s rule on the same pane.
   */
  it("asserts nothing about settings it has not read", () => {
    const html = draw();
    expect(html).toContain("Reading how mail is set up");
    expect(html).not.toContain('data-testid="pane-mail-empty"');
    expect(html).not.toContain('data-testid="pane-mail-set"');
    expect(html).not.toContain("Send a test");
  });
});
