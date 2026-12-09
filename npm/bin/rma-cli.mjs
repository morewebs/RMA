#!/usr/bin/env node
import { runTool } from "./openremote.mjs";

runTool("cli", process.argv.slice(2))
  .then((code) => process.exit(code))
  .catch((error) => {
    process.stderr.write(`rma-cli: ${error.message}\n`);
    process.exit(1);
  });
