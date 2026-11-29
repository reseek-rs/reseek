import { expect, it } from "vitest";

import { withKnownAttributes } from "./attributes";

it("keeps a file's figures that can't be true as unknown", () => {
  const wrapped = 4_294_967_295;
  expect(withKnownAttributes({ length: wrapped, bitRate: wrapped, sampleRate: wrapped })).toEqual({
    length: null,
    bitRate: null,
    sampleRate: null
  });
  const fine = { length: 300, bitRate: 0, sampleRate: 44_100 };
  expect(withKnownAttributes(fine)).toEqual(fine);
  // a depth a peer can't mean beside a real sample rate, which the quality is written from
  expect(withKnownAttributes({ sampleRate: 96_000, bitDepth: wrapped })).toEqual({
    sampleRate: 96_000,
    bitDepth: null
  });
});
