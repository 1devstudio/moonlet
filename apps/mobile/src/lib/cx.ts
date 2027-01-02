// The phone's class names, merged as the desktop's `cx` (lib/cx.ts there): a
// later class wins over an earlier one for the same property. Here `ui-text-N`
// and `chrome-text-N` are font sizes like any other, as the `text-[Npx]` they
// replaced were: the later size wins over either, and drops an earlier
// `leading-*`.

import { extendTailwindMerge } from "tailwind-merge";

const size = (v: string) => /^\d+(\.\d+)?$/.test(v);

const merge = extendTailwindMerge({
  extend: { classGroups: { "font-size": [{ "ui-text": [size] }, { "chrome-text": [size] }] } },
});

export function cx(...c: (string | false | null | undefined)[]) {
  return merge(c.filter(Boolean).join(" "));
}
