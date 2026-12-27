import assert from "node:assert/strict";
import { test } from "node:test";
import { decode } from "../src/face.ts";
import { codeOf, holderId, idOf, keysOf, makeDevice, open, seal, unwrap, wrap } from "../src/sealing.ts";

const bytes = (text: string) => new TextEncoder().encode(text);
const same = (what: string) => new Uint8Array(32).fill(what.charCodeAt(0));

// The desktop and the native client have made these.

test("the page names and opens things as the others do", async () => {
  const keys = await keysOf(new Uint8Array(32).fill(7));
  const things = [
    { kind: "text" as const, data: bytes("hello") },
    { kind: "richText" as const, data: bytes("<b>hello") },
  ];
  assert.equal(await idOf(keys, things), "682285adf130d38247bb04f0143f5a4d");
  const theirs = Uint8Array.from(Buffer.from("01".repeat(12) + "2887389bfbe2c32abaedc5816be8f699bea563ac26", "hex"));
  assert.deepEqual(await open(keys, "face", "a", theirs), bytes("hello"));
  // Nobody can put one in the place of another.
  assert.equal(await open(keys, "body", "a", theirs), undefined);
  assert.equal(await open(keys, "face", "b", theirs), undefined);
  const sealed = await seal(keys, "icon", "c", bytes("mine"));
  assert.deepEqual(await open(keys, "icon", "c", sealed), bytes("mine"));
  assert.equal(await open(await keysOf(same("x")), "icon", "c", sealed), undefined);
});

test("a browser opens a key that the native client has wrapped for it", async () => {
  const publicKey = decode("BG/wO5SSQc4drdQ1GeaWDgqFtBppoFwygQOqK84VlMoWPE91OlW/AdxT9sCwx+7ni0DG/30lqW4igrmJzvccFEo=");
  const jwk = {
    ...{ kty: "EC", crv: "P-256", d: "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE" },
    x: "b_A7lJJBzh2t1DUZ5pYOCoW0GmmgXDKBA6orzhWUyhY",
    y: "PE91OlW_AdxT9sCwx-7ni0DG_30lqW4igrmJzvccFEo",
  };
  const own = await crypto.subtle.importKey("jwk", jwk, { name: "ECDH", namedCurve: "P-256" }, false, ["deriveBits"]);
  const device = { own, public: publicKey };
  const wrapped = decode(
    "BKN7GjCr0YCxoa0mifPEAc2+9aa5KyKFH/Mrl/0HQ2T+ruOc4e23ZniwUlTtcEgJP4xAWQybj/ukjMesOdvYgxfzf0SOsSQtFu0zu6g8QLAqpFjUC65D/w7NL483iAvrq5PUNcQ0H61NReAKVj0JjDw=",
  );
  assert.deepEqual(await unwrap(wrapped, device), new Uint8Array(32).fill(9));
  assert.equal(await holderId(publicKey), "256b1be32745d1d1c9d49121cc87bc45");
  assert.equal(await codeOf(publicKey), "8Z84-YDQJ-7M3W");
});

test("only the device that a key is for opens it", async () => {
  const [one, other] = [await makeDevice(), await makeDevice()];
  const wrapped = await wrap(same("k"), one.public);
  assert.deepEqual(await unwrap(wrapped, one), same("k"));
  await assert.rejects(unwrap(wrapped, other));
  const rsa = { name: "RSA-OAEP", hash: "SHA-256", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]) };
  const pair = await crypto.subtle.generateKey(rsa, false, ["encrypt", "decrypt"]);
  const publicKey = new Uint8Array(await crypto.subtle.exportKey("spki", pair.publicKey));
  const forRsa = await wrap(same("k"), publicKey);
  assert.deepEqual(new Uint8Array(await crypto.subtle.decrypt(rsa, pair.privateKey, forRsa)), same("k"));
});
