param([Parameter(Mandatory=$true)][string]$Binary,[Parameter(Mandatory=$true)][string]$Output,[string]$Revision=$env:GITHUB_SHA)
$ErrorActionPreference='Stop'
$version = (& $Binary --version).Trim()
if ($LASTEXITCODE -ne 0 -or $version -cnotmatch '^agent-job-relay ((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-rc[1-9][0-9]*)?)$') { throw 'Native executable version check failed' }
$nativeVersion=$Matches[1]
$description=@{format=1;platform='win32-x64';version=$nativeVersion;sha256=(Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash.ToLowerInvariant();revision=$Revision}
$destination=if([IO.Path]::IsPathRooted($Output)){$Output}else{Join-Path (Get-Location).ProviderPath $Output}
[IO.File]::WriteAllText([IO.Path]::GetFullPath($destination),($description | ConvertTo-Json),[Text.UTF8Encoding]::new($false))
