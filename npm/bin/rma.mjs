#!/usr/bin/env node
import { main } from "./openremote.mjs";

main(process.argv.slice(2), { command: "rma" })
  .then((code) => process.exit(code))
  .catch((error) => {
    process.stderr.write(`rma: ${error.message}\n`);
    process.exit(1);
  });
