#Requires -Version 7.0
# Pure local HTTP fixture contract. No GUI, product browser, profile or public network.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/qa-http-fixture.ps1"

# Load only the fixture-building function, which is independent of the Windows
# GUI APIs in qa-common. Do not remove qa-common's Windows platform guard.
$tokens=$null; $errors=$null
$ast=[Management.Automation.Language.Parser]::ParseFile("$PSScriptRoot/qa-common.ps1",[ref]$tokens,[ref]$errors)
if ($errors.Count) { throw 'Cannot parse QA common helpers.' }
$generator=$ast.Find({param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'New-QaPages'},$true)
if (-not $generator) { throw 'Missing QA page generator.' }
. ([scriptblock]::Create($generator.Extent.Text))

$fixture=$null
$client=$null
$scratch=Join-Path ([IO.Path]::GetTempPath()) ('nimbo-http-test-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $scratch | Out-Null
try {
    $fixture=New-QaHttpFixture
    $handler=[Net.Http.HttpClientHandler]::new()
    $handler.UseProxy=$false
    $handler.AllowAutoRedirect=$false
    $client=[Net.Http.HttpClient]::new($handler)
    $client.Timeout=[TimeSpan]::FromSeconds(8)
    $pages=@(New-QaPages $scratch 3 -Fixture $fixture)
    if ($pages.Count -ne 3) { throw 'Expected three generated pages.' }
    # Workload HTML is byte-identical across independent invocations despite
    # distinct random route and server identities; smoke pages remain unique.
    $workA=Join-Path $scratch 'work-a'; $workB=Join-Path $scratch 'work-b'
    New-Item -ItemType Directory -Path $workA,$workB | Out-Null
    $second=New-QaHttpFixture
    try {
        $firstWork=@(New-QaPages $workA 3 -Workload -Fixture $fixture)
        $secondWork=@(New-QaPages $workB 3 -Workload -Fixture $second)
        for($i=0;$i -lt 3;$i++) {
            if ($firstWork[$i].sha256 -cne $secondWork[$i].sha256 -or $firstWork[$i].title -cne $secondWork[$i].title -or $firstWork[$i].route -ceq $secondWork[$i].route) {
                throw 'Benchmark workload bytes not reproducible across servers.'
            }
        }
    } finally { $second.Dispose() }
    'ok: versioned benchmark fixture hashes match across independent servers, with unique routes'

    foreach ($page in $pages) {
        $uri=[Uri]$page.url
        if ($uri.Scheme -cne 'http' -or $uri.Host -cne '127.0.0.1' -or $uri.Port -ne $fixture.Port -or
            $fixture.Count($page.route) -ne 0) {
            throw 'Fixture URL must be literal loopback and initially unrequested.'
        }
        for ($i=0;$i -lt 2;$i++) {
            $reply=$client.GetAsync($uri).GetAwaiter().GetResult()
            try {
                if ([int]$reply.StatusCode -ne 200 -or -not $reply.Headers.CacheControl.NoStore) {
                    throw 'Fixture response missing success/no-store.'
                }
                $bytes=$reply.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult()
                if ([Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)) -cne $page.sha256) {
                    throw 'Served body differs from recorded fixture SHA-256.'
                }
            } finally { $reply.Dispose() }
        }
        if ($fixture.Count($page.route) -ne 2) { throw 'Exact GET counts were not retained.' }
        $request=[Net.Http.HttpRequestMessage]::new([Net.Http.HttpMethod]::Head,$uri)
        try {
            $reply=$client.SendAsync($request).GetAwaiter().GetResult()
            try {
                if ([int]$reply.StatusCode -ne 200 -or $reply.Content.ReadAsByteArrayAsync().GetAwaiter().GetResult().Length -ne 0) {
                    throw 'HEAD returned incorrect response.'
                }
            } finally { $reply.Dispose() }
        } finally { $request.Dispose() }
        if ($fixture.Count($page.route) -ne 2) { throw 'HEAD incorrectly counted as a page GET.' }
    }
    $counts=@(Get-QaFixtureCounts $fixture $pages -RequireVisited)
    if ($counts.Count -ne 3 -or @($counts | Where-Object requests -ne 2).Count -ne 0) {
        throw 'Fixture evidence counters disagree.'
    }
    # Unknown paths and encoded traversal remain unmapped even if a local
    # file with the guessed name exists. There is no document-root reader.
    [IO.File]::WriteAllText((Join-Path $scratch 'secret.html'),'synthetic-not-registered')
    foreach ($path in @('/secret.html','/unknown.html','/%2e%2e/secret.html')) {
        $reply=$client.GetAsync("http://127.0.0.1:$($fixture.Port)$path").GetAwaiter().GetResult()
        try {
            if ([int]$reply.StatusCode -ne 404) { throw 'Unregistered route was served.' }
        } finally { $reply.Dispose() }
    }
    $rejected=$false
    try { $null=$fixture.Register($pages[0].route,[byte[]]@(1,2)) } catch { $rejected=$true }
    if (-not $rejected) { throw 'Duplicate fixture route was accepted.' }
    $rejected=$false
    try { $null=$fixture.Register('/../secret.html',[byte[]]@(1,2)) } catch { $rejected=$true }
    if (-not $rejected) { throw 'Traversal route registration accepted.' }
    $port=$fixture.Port
    # An idle speculative socket must not prevent fixture shutdown.
    $idle=[Net.Sockets.TcpClient]::new()
    try {
        $idle.Connect([Net.IPAddress]::Loopback,$port)
        $fixture.Dispose(); $fixture=$null
    } finally { $idle.Dispose() }
    $closed=$false
    $probe=[Net.Sockets.TcpClient]::new()
    try {
        try { $probe.Connect([Net.IPAddress]::Loopback,$port) } catch { $closed=$true }
    } finally { $probe.Dispose() }
    if (-not $closed) { throw 'Disposed fixture still accepts connections.' }
    'ok: loopback fixture; exact SHA and GET counts, no-store, HEAD, no disk/root mapping, rejects duplicates/traversal, releases listener and idle client'
} finally {
    try { if ($client) { $client.Dispose() } } finally {
        try { if ($fixture) { $fixture.Dispose() } } finally {
            Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
