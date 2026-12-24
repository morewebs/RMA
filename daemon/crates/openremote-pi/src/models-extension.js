// Written by RMA and loaded with `-e` for one chat. Adds the chat's model
// connection as a provider.

// Outlives a /reload, which runs this file again.
const SETUP = Symbol.for("rma.models.setup");

export default function (pi) {
  // Taken out of the environment, which Pi hands to its shell: it holds the key.
  globalThis[SETUP] ??= process.env.OPENREMOTE_PI_MODELS;
  delete process.env.OPENREMOTE_PI_MODELS;
  const { id, provider } = JSON.parse(globalThis[SETUP]);
  pi.registerProvider(id, provider);
}
