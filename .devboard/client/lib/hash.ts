/**
 * FNV-1a over the identity's UTF-8 bytes: a fixed 16-hex-digit key that is
 * pure ASCII, well inside the header's 255-character bound. Every idempotency
 * key the page derives from an identity shares it.
 */
export function fnv1a64(value: string): string {
  let hash = 0xcbf29ce484222325n;
  for (const byte of new TextEncoder().encode(value)) {
    hash ^= BigInt(byte);
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return hash.toString(16).padStart(16, "0");
}
