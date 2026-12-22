import { expect, test } from "bun:test";
import { MOST_FILE_BYTES } from "@notes/contract";
import { base64ToBytes, prepareAttachment } from "./attachments";

test("an attachment keeps every byte, or its place on this computer when it is too large", async () => {
  const bytes = Uint8Array.from({ length: MOST_FILE_BYTES }, (_, i) => i);
  const file = new File([bytes], "sample.bin");
  const { data } = await prepareAttachment(file);
  expect(data).toBe(Buffer.from(bytes).toString("base64"));
  expect(base64ToBytes(data)).toEqual(bytes);
  expect((await prepareAttachment(new File([bytes, "x"], file.name))).data).toBe("");

  const picked = {
    name: "notes.txt",
    mime: "text/plain",
    size: 3,
    localPath: "/reports/notes.txt",
  };
  const far = await prepareAttachment(picked);
  expect([far.data, far.meta.localPath]).toEqual(["", picked.localPath]);
  expect(atob((await prepareAttachment({ ...picked, data: btoa("abc") })).data)).toBe("abc");
});
