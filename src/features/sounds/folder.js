// The user's own cue files live in a folder only the shell can read. That
// half is not built, so this says it is unavailable and changes nothing. The
// shell version keeps this shape: `read(name)` resolves to the bytes of
// `<name>.<ext>`, trying CUE_EXTENSIONS in order, or null when there is no
// usable file (empty, a folder, or over MAX_CUE_BYTES); names that fail
// validCueName are refused.

export const soundFolder = Object.freeze({
  available: false,
  read: async (_name) => null,
  // Creates the folder if needed and shows it.
  open: async () => ({ status: 'unavailable' }),
  // (handler): the folder was asked to be read again; resolves to the unsubscribe.
  listen: async (_handler) => () => {},
})
