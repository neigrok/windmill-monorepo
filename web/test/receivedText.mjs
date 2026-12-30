// The whole body a page sent to a test's server, or null where the page went away in the middle of it: then nobody waits
// for an answer. Left uncaught, that fails a file whose tests are all green.
export async function receivedText(request) {
  const chunks = [];
  try {
    for await (const chunk of request) chunks.push(chunk);
  } catch (error) {
    if (error.code !== 'ECONNRESET') throw error;
    return null;
  }
  return Buffer.concat(chunks).toString();
}
