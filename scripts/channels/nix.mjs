// The release flake.nix is pinned to. Copy the output over nix/release.json
// once the release is public. See release.mjs for the command line.
import { runGenerator } from './release.mjs'

export const nixRelease = (release) => ({ version: release.version, sha256: release.hash('RMA-x86_64.AppImage') })

runGenerator(import.meta.url, (release) => ({ 'release.json': `${JSON.stringify(nixRelease(release), null, 2)}\n` }))
