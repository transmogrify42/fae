// Encrypts the parts of a history, and opens them. `sealing.rs` and `holding.rs` do the same, with
// the same names for everything.

import type { Thing } from "./face.ts";

export type Piece = "face" | "body" | "icon" | "group";

type Bytes = Uint8Array<ArrayBuffer>;

const NONCE = 12;
/** Points on P-256 have this length. */
const POINT = 65;

const EC = { name: "ECDH", namedCurve: "P-256" };
const HMAC = { name: "HMAC", hash: "SHA-256" };

const bytes = (text: string): Bytes => new TextEncoder().encode(text);

function join(...parts: Uint8Array[]): Bytes {
  const all = new Uint8Array(parts.reduce((sum, { length }) => sum + length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

const hex = (data: Uint8Array): string => [...data].map((byte) => byte.toString(16).padStart(2, "0")).join("");

/** Browsers only have what this needs on pages that came over an encrypted connection. */
export const canSeal = (): boolean => crypto.subtle !== undefined;

/** What a history is encrypted with. A browser can keep these keys, and never gives them away. */
export type Keys = { seal: CryptoKey; ids: CryptoKey };

export async function keysOf(key: Bytes): Promise<Keys> {
  const base = await crypto.subtle.importKey("raw", key, "HKDF", false, ["deriveKey"]);
  const derive = (info: string, to: AesKeyGenParams | HmacImportParams, uses: KeyUsage[]): Promise<CryptoKey> =>
    crypto.subtle.deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(), info: bytes(info) }, base, to, false, uses);
  return {
    seal: await derive("fae clipboard seal", { name: "AES-GCM", length: 256 }, ["encrypt", "decrypt"]),
    ids: await derive("fae clipboard id", { ...HMAC, length: 256 } as HmacImportParams, ["sign"]),
  };
}

/** The same content always has the same one. */
export async function idOf({ ids }: Keys, things: Thing[]): Promise<string> {
  const parts = things.flatMap(({ kind, data }) => {
    const size = new DataView(new ArrayBuffer(8));
    size.setBigUint64(0, BigInt(data.length), true);
    return [bytes(kind[0]!), new Uint8Array(size.buffer), data];
  });
  return hex(new Uint8Array(await crypto.subtle.sign(HMAC, ids, join(...parts))).subarray(0, 16));
}

const under = (piece: Piece, id: string, nonce: Bytes): AesGcmParams => ({
  name: "AES-GCM",
  iv: nonce,
  additionalData: bytes(`${piece} ${id}`),
});

export async function seal({ seal }: Keys, piece: Piece, id: string, data: Bytes): Promise<Bytes> {
  const nonce = crypto.getRandomValues(new Uint8Array(NONCE));
  return join(nonce, new Uint8Array(await crypto.subtle.encrypt(under(piece, id, nonce), seal, data)));
}

/** None if someone has changed it, or if it has another key. */
export async function open({ seal }: Keys, piece: Piece, id: string, sealed: Bytes): Promise<Bytes | undefined> {
  const how = under(piece, id, sealed.slice(0, NONCE));
  const data = await crypto.subtle.decrypt(how, seal, sealed.subarray(NONCE)).catch(() => undefined);
  return data && new Uint8Array(data);
}

// The key of a history, encrypted for one device or certificate.

const KEM = join(bytes("KEM"), Uint8Array.of(0, 0x10));
const SUITE = join(bytes("HPKE"), Uint8Array.of(0, 0x10, 0, 1, 0, 2));
const ABOUT = bytes("fae clipboard history");

async function sign(key: Bytes, data: Bytes): Promise<Bytes> {
  // An empty key is the same as one of zeros, and browsers don't take empty ones.
  const raw = key.length === 0 ? new Uint8Array(32) : key;
  const imported = await crypto.subtle.importKey("raw", raw, HMAC, false, ["sign"]);
  return new Uint8Array(await crypto.subtle.sign(HMAC, imported, data));
}

const extract = (suite: Bytes, salt: Bytes, label: string, from: Bytes): Promise<Bytes> =>
  sign(salt, join(bytes("HPKE-v1"), suite, bytes(label), from));

async function expand(suite: Bytes, from: Bytes, label: string, about: Bytes, length: number): Promise<Bytes> {
  const all = join(Uint8Array.of(0, length), bytes("HPKE-v1"), suite, bytes(label), about, Uint8Array.of(1));
  return (await sign(from, all)).slice(0, length);
}

async function schedule(shared: Bytes, start: Bytes, publicKey: Bytes): Promise<[CryptoKey, AesGcmParams]> {
  const none = new Uint8Array();
  const first = await extract(KEM, none, "eae_prk", shared);
  const secret = await expand(KEM, first, "shared_secret", join(start, publicKey), 32);
  const context = join(
    Uint8Array.of(0),
    await extract(SUITE, none, "psk_id_hash", none),
    await extract(SUITE, none, "info_hash", ABOUT),
  );
  const from = await extract(SUITE, secret, "secret", none);
  const key = await expand(SUITE, from, "key", context, 32);
  const iv = await expand(SUITE, from, "base_nonce", context, NONCE);
  return [await crypto.subtle.importKey("raw", key, "AES-GCM", false, ["encrypt", "decrypt"]), { name: "AES-GCM", iv }];
}

async function agree(own: CryptoKey, point: Bytes): Promise<Bytes> {
  const other = await crypto.subtle.importKey("raw", point, EC, false, []);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "ECDH", public: other }, own, 256));
}

/** The key of this browser. It can be used here, but never read. */
export type Device = { own: CryptoKey; public: Bytes };

export async function makeDevice(): Promise<Device> {
  const pair = await crypto.subtle.generateKey(EC, false, ["deriveBits"]);
  return { own: pair.privateKey, public: new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)) };
}

/** Encrypts it for a device, or for a certificate whose key is on P-256 or an RSA one. */
export async function wrap(key: Bytes, publicKey: Bytes): Promise<Bytes> {
  if (publicKey.length !== POINT || publicKey[0] !== 4) {
    const how = { name: "RSA-OAEP", hash: "SHA-256" };
    const rsa = await crypto.subtle.importKey("spki", publicKey, how, false, ["encrypt"]);
    return new Uint8Array(await crypto.subtle.encrypt(how, rsa, key));
  }
  const once = await makeDevice();
  const [cipher, how] = await schedule(await agree(once.own, publicKey), once.public, publicKey);
  return join(once.public, new Uint8Array(await crypto.subtle.encrypt(how, cipher, key)));
}

export async function unwrap(wrapped: Bytes, device: Device): Promise<Bytes> {
  const start = wrapped.slice(0, POINT);
  const [cipher, how] = await schedule(await agree(device.own, start), start, device.public);
  return new Uint8Array(await crypto.subtle.decrypt(how, cipher, wrapped.subarray(POINT)));
}

const hash = async (data: Bytes): Promise<Bytes> => new Uint8Array(await crypto.subtle.digest("SHA-256", data));

/** How a history calls a device or a certificate. */
export const holderId = async (publicKey: Bytes): Promise<string> => hex((await hash(publicKey)).subarray(0, 16));

/** What someone compares on both devices. */
export async function codeOf(publicKey: Bytes): Promise<string> {
  const LETTERS = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  const start = (await hash(join(bytes("fae clipboard code"), publicKey))).subarray(0, 12);
  const letters = [...start].map((byte) => LETTERS[byte % 32]).join("");
  return letters.match(/.{4}/g)!.join("-");
}
