// @vitest-environment node
import { describe, expect, it, vi } from "vitest";
import { readCsvSample } from "@/lib/domain/csv-profile";

const chunkSize = 64 * 1024;

describe("source file previews", () => {
  it("stops reading once it has the header and 200 nonempty records", async () => {
    const lines = Array.from({ length: 200 }, (_, i) => String(i));
    const file = new Blob(["id\r\n,,\r\n", lines.join("\n"), "\n", "tail\n".repeat(100_000)]);
    const reads = vi.spyOn(file, "slice");
    expect(await readCsvSample(file)).toEqual([["id"], ...lines.map((line) => [line])]);
    expect(reads.mock.calls).toEqual([[0, chunkSize]]);
  });

  it.each([
    { encoded: '""', decoded: '"' },
    { encoded: "\r\n", decoded: "\r\n" },
    { encoded: "é", decoded: "é" },
  ])(
    "preserves $encoded split across reads inside a quoted field",
    async ({ encoded, decoded }) => {
      // Put the first byte of the interesting sequence at the end of the first read.
      const prefix = 'id,note\r\n1,"';
      const filler = "a".repeat(chunkSize - 1 - prefix.length);
      const file = new Blob([prefix, filler, encoded, 'z"\r\n\r\n2,last']);
      expect(await readCsvSample(file)).toEqual([
        ["id", "note"],
        ["1", filler + decoded + "z"],
        ["2", "last"],
      ]);
    },
  );

  it("finishes the final record at EOF and preserves file-text UTF-8 decoding", async () => {
    const file = new Blob([
      new Uint8Array([0xef, 0xbb, 0xbf]),
      'name,value\n"x",',
      new Uint8Array([0xc3]),
    ]);
    expect(await readCsvSample(file)).toEqual([
      ["name", "value"],
      ["x", "�"],
    ]);
  });

  it("stops a superseded selection before requesting another slice", async () => {
    const file = new Blob(['id,note\n1,"', "a".repeat(chunkSize * 3)]);
    const reads = vi.spyOn(file, "slice");
    expect(await readCsvSample(file, () => false)).toBeNull();
    expect(reads).toHaveBeenCalledTimes(1);
  });
});
