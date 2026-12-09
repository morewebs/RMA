#!/usr/bin/env node
import { runTool } from "./openremote.mjs";

runTool("mcp", process.argv.slice(2))
  .then((code) => process.exit(code))
  .catch((error) => {
    process.stderr.write(`rma-mcp: ${error.message}\n`);
    process.exit(1);
  });
