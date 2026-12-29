# The SSH server for scripts/machines-e2e.sh on a Windows runner: keys only,
# and a user called plain who may not administer the computer.
param([Parameter(Mandatory)][string]$PublicKey)
$ErrorActionPreference = 'Stop'

if (-not (Get-Service sshd -ErrorAction SilentlyContinue)) {
    Add-WindowsCapability -Online -Name 'OpenSSH.Server~~~~0.0.1.0' | Out-Null
}
# The first start writes the host keys and the config.
Start-Service sshd

$folder = Join-Path $env:ProgramData 'ssh'
$keys = Join-Path $folder 'machines_keys'
Copy-Item -LiteralPath $PublicKey -Destination $keys -Force
# Only the system and administrators may change it, or sshd does not read it.
& icacls $keys /inheritance:r /grant 'SYSTEM:F' /grant 'BUILTIN\Administrators:F' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'icacls failed' }
# Owned by a user, it would count for that user only.
& icacls $keys /setowner 'BUILTIN\Administrators' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'icacls failed' }

@"
Port 22
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
AuthorizedKeysFile __PROGRAMDATA__/ssh/machines_keys
Subsystem sftp sftp-server.exe
"@ | Set-Content -LiteralPath (Join-Path $folder 'sshd_config') -Encoding ascii

$password = ConvertTo-SecureString "Rma-$([Guid]::NewGuid())" -AsPlainText -Force
New-LocalUser -Name 'plain' -Password $password -AccountNeverExpires | Out-Null
Add-LocalGroupMember -Group 'Users' -Member 'plain' -ErrorAction SilentlyContinue
# Windows Server 2025 lets in only the members of this group.
if (Get-LocalGroup 'OpenSSH Users' -ErrorAction SilentlyContinue) {
    Add-LocalGroupMember -Group 'OpenSSH Users' -Member 'plain'
}

Restart-Service sshd
Get-Service sshd
