import { describe, expect, it } from "vitest";

import {
  carries,
  connectionBody,
  connectionHealth,
  connectionLabel,
  connectionTarget,
  directionLabel,
  directionMeaning,
  hostOf,
  providerLabel,
  s3Settings,
  trustPolicy,
  type Connection,
  type ConnectionFields,
} from "@/lib/domain/connections";

/**
 * The words the Connections page and the Pipeline share for one connection
 * (#1608). Each is a fact a reader acts on — which direction, whether it was
 * ever tested, where it points — so each is pinned here rather than read off a
 * screenshot.
 */

function connection(overrides: Partial<Connection> = {}): Connection {
  return {
    id: "01jmconn000000000000000001",
    name: "acme-drops",
    display_name: null,
    provider: "s3",
    directions: ["ingress", "egress"],
    settings: {
      bucket: "acme-tenant-drops",
      prefix: "tenants/acme/",
      region: "us-east-1",
      role_arn: "arn:aws:iam::123456789012:role/er-ingest",
      external_id: "er-abc",
    },
    active: true,
    created_at: "2026-09-21T09:00:00Z",
    last_checked_at: null,
    last_check_ok: null,
    last_check_detail: null,
    instance_url: null,
    auth_kind: null,
    api_version: null,
    ...overrides,
  };
}

const salesforce = connection({
  name: "acme-prod",
  provider: "salesforce",
  settings: { instance_url: "https://acme.my.salesforce.com" },
  instance_url: "https://acme.my.salesforce.com",
});

describe("naming a connection", () => {
  it("prefers the human label, and falls back to the handle", () => {
    expect(connectionLabel(connection())).toBe("acme-drops");
    expect(connectionLabel(connection({ display_name: "Acme drops" }))).toBe("Acme drops");
    expect(connectionLabel(connection({ display_name: "  " }))).toBe("acme-drops");
  });

  it("names the providers it knows and keeps the server's word for one it does not", () => {
    expect(providerLabel("s3")).toBe("Amazon S3");
    expect(providerLabel("salesforce")).toBe("Salesforce");
    expect(providerLabel("sftp")).toBe("sftp");
  });

  it("says a direction as In or Out, with what it means", () => {
    expect(directionLabel("ingress")).toBe("In");
    expect(directionLabel("egress")).toBe("Out");
    expect(directionLabel("sideways")).toBe("sideways");
    expect(directionMeaning("ingress")).toBe("can feed a dataset");
    expect(directionMeaning("egress")).toBe("can receive a dataset's results");
    expect(directionMeaning("sideways")).toBe("sideways");
    expect(carries(connection({ directions: ["ingress"] }), "egress")).toBe(false);
    expect(carries(connection({ directions: ["ingress"] }), "ingress")).toBe(true);
  });
});

describe("where a connection points", () => {
  it("is the bucket and prefix for S3, normalised to one trailing slash", () => {
    expect(connectionTarget(connection())).toBe("s3://acme-tenant-drops/tenants/acme/");
    expect(
      connectionTarget(connection({ settings: { bucket: "b", prefix: "", region: "r" } })),
    ).toBe("s3://b/");
  });

  it("is the My Domain host for Salesforce", () => {
    expect(connectionTarget(salesforce)).toBe("acme.my.salesforce.com");
    expect(connectionTarget({ ...salesforce, instance_url: null })).toBeNull();
    expect(hostOf("not a url")).toBe("not a url");
  });

  it("knows an operator's converged connection, read with this system's own access", () => {
    const host = connection({
      settings: { bucket: "b", prefix: "p", region: "us-east-1", identity: "host" },
    });
    expect(s3Settings(host)).toMatchObject({ host_identity: true, role_arn: "", external_id: "" });
    expect(s3Settings(connection())?.host_identity).toBe(false);
  });

  it("reads S3 settings defensively, since they arrive as untyped JSON", () => {
    expect(s3Settings(connection())?.external_id).toBe("er-abc");
    expect(s3Settings(connection({ settings: null }))).toBeNull();
    expect(s3Settings(connection({ settings: { bucket: 7 } }))?.bucket).toBe("");
    expect(s3Settings(salesforce)).toBeNull();
  });
});

describe("a connection's health", () => {
  it("is 'not tested' until a test has run — never a green it did not earn", () => {
    expect(connectionHealth(connection())).toEqual({
      tone: "neutral",
      label: "Not tested",
      detail: null,
      at: null,
    });
  });

  it("is the last test's outcome, with what it found and when", () => {
    expect(
      connectionHealth(
        connection({
          last_checked_at: "2026-09-24T05:00:00Z",
          last_check_ok: false,
          last_check_detail: "AccessDenied",
        }),
      ),
    ).toEqual({
      tone: "negative",
      label: "Test failed",
      detail: "AccessDenied",
      at: "2026-09-24T05:00:00Z",
    });
    expect(
      connectionHealth(connection({ last_checked_at: "2026-09-24T05:00:00Z", last_check_ok: true }))
        .label,
    ).toBe("Test passed");
  });
});

describe("the create body", () => {
  const s3: ConnectionFields = {
    provider: "s3",
    name: " acme-drops ",
    display_name: "",
    directions: ["egress", "ingress"],
    bucket: "acme-tenant-drops",
    prefix: " tenants/acme ",
    region: "us-east-1",
    role_arn: "arn:aws:iam::123456789012:role/er-ingest",
    instance_url: "ignored",
    client_id: "ignored",
    client_secret: "ignored",
  };

  it("always names its provider, so er-server never reads it as the pre-#1604 shape", () => {
    expect(connectionBody(s3)).toEqual({
      ok: true,
      body: {
        provider: "s3",
        name: "acme-drops",
        directions: ["ingress", "egress"],
        settings: {
          bucket: "acme-tenant-drops",
          prefix: "tenants/acme",
          region: "us-east-1",
          role_arn: "arn:aws:iam::123456789012:role/er-ingest",
        },
      },
    });
  });

  it("sends a label only when one was given", () => {
    const built = connectionBody({ ...s3, display_name: " Acme drops " });
    expect(built.ok && built.body.display_name).toBe("Acme drops");
  });

  it("names the first thing missing", () => {
    expect(connectionBody({ ...s3, name: " " })).toEqual({
      ok: false,
      error: "Give the connection a name.",
    });
    expect(connectionBody({ ...s3, directions: [] })).toMatchObject({ ok: false });
    expect(connectionBody({ ...s3, bucket: "" })).toEqual({
      ok: false,
      error: "The bucket is required.",
    });
    expect(connectionBody({ ...s3, role_arn: "" })).toEqual({
      ok: false,
      error: "The role ARN is required.",
    });
  });

  it("carries Salesforce's credentials at the top level, as er-server reads them", () => {
    const sf: ConnectionFields = {
      ...s3,
      provider: "salesforce",
      name: "acme-prod",
      directions: ["ingress"],
      instance_url: "https://acme.my.salesforce.com",
      client_id: "key",
      client_secret: "secret",
    };
    expect(connectionBody(sf)).toEqual({
      ok: true,
      body: {
        provider: "salesforce",
        name: "acme-prod",
        directions: ["ingress"],
        instance_url: "https://acme.my.salesforce.com",
        client_id: "key",
        client_secret: "secret",
      },
    });
    expect(connectionBody({ ...sf, instance_url: "" })).toMatchObject({ ok: false });
    expect(connectionBody({ ...sf, client_id: "" })).toMatchObject({ ok: false });
    expect(connectionBody({ ...sf, client_secret: "" })).toEqual({
      ok: false,
      error: "The consumer secret is required.",
    });
  });
});

describe("the trust policy an S3 connection's role needs (#1662)", () => {
  const aws = {
    principal: "arn:aws:iam::123456789012:root",
    principal_arn_like: "arn:aws:iam::123456789012:role/er-prod-*",
  };

  it("trusts the account, only from the deployment's roles and only with the external ID", () => {
    expect(JSON.parse(trustPolicy(aws, "er-abc123"))).toEqual({
      Version: "2012-10-17",
      Statement: [
        {
          Effect: "Allow",
          Principal: { AWS: "arn:aws:iam::123456789012:root" },
          Action: "sts:AssumeRole",
          Condition: {
            StringEquals: { "sts:ExternalId": "er-abc123" },
            ArnLike: { "aws:PrincipalArn": "arn:aws:iam::123456789012:role/er-prod-*" },
          },
        },
      ],
    });
  });

  it("is pretty-printed, because it is pasted into the IAM console as it stands", () => {
    expect(trustPolicy(aws, "er-abc123").split("\n").length).toBeGreaterThan(10);
  });
});
