// The registry version a request carries, as its HTTP framework presents it. It is a JSON integer within the
// safe-integer range, or the request is malformed; one below the server's minSchema, a negative one included, must
// upgrade. Answers the refusal's code, or null for a version the server serves.

const JSON_INTEGER = /^-?(0|[1-9][0-9]*)$/;

export function versionRefusal(version, minSchema) {
  if (typeof version !== 'string' || !JSON_INTEGER.test(version)) return 'malformed';
  const value = Number(version);
  if (!Number.isSafeInteger(value)) return 'malformed';
  return value < minSchema ? 'upgrade-required' : null;
}

// §9.1's version check as the response it answers, before anyone is served: a refused version carries no `as`,
// `400 malformed` or `426 upgrade-required`. Null for a version the server goes on to serve.
export function versionResponse(version, minSchema, { epoch, serverTime }) {
  const refusal = versionRefusal(version, minSchema);
  if (refusal === null) return null;
  return { status: refusal === 'malformed' ? 400 : 426, body: { serverTime, epoch, error: refusal } };
}
