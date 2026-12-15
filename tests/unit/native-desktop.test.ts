import { describe, expect, it } from "vitest";
import { validateExternalHttpsUrl } from "../../src/renderer/app/nativeDesktop";

describe("validateExternalHttpsUrl", () => {
  it("accepts HTTPS URLs and returns their canonical form", () => {
    expect(validateExternalHttpsUrl("https://example.com/path")).toBe(
      "https://example.com/path"
    );
  });

  it.each([
    ["http://example.com", "Only credential-free HTTPS URLs may be opened externally."],
    ["javascript:alert(1)", "Only credential-free HTTPS URLs may be opened externally."],
    ["https://user:pass@example.com", "Only credential-free HTTPS URLs may be opened externally."],
    ["not a url", "External URL is invalid."],
    ["", "External URL must contain 1 to 2048 characters."],
    ["https://" + "a".repeat(2048), "External URL must contain 1 to 2048 characters."],
  ])("rejects %s", (url, message) => {
    expect(() => validateExternalHttpsUrl(url)).toThrow(message);
  });
});
