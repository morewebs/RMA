#!/usr/bin/env node
import { main } from "./openremote.mjs";

main(process.argv.slice(2), { command: "moreweb" })
  .then((code) => process.exit(code))
  .catch((error) => {
    process.stderr.write(`moreweb: ${error.message}\n`);
    process.exit(1);
  });
