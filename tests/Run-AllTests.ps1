$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$swAll = [System.Diagnostics.Stopwatch]::StartNew()
$script:passed = 0
$script:failed = 0
$tempBase = if (Test-Path -LiteralPath $env:TEMP) { (Get-Item -LiteralPath $env:TEMP).FullName } else { [System.IO.Path]::GetTempPath() }
$script:testTempRoot = Join-Path $tempBase ("UnityMeshTests_" + [Guid]::NewGuid().ToString("N").Substring(0, 8))

function Assert-True([bool]$cond, [string]$msg) {
    if (-not $cond) {
        throw "Assertion failed: $msg"
    }
}

function Assert-Equal($actual, $expected, [string]$msg) {
    if ($actual -ne $expected) {
        throw "Assertion failed ($msg): expected='$expected' actual='$actual'"
    }
}

function Invoke-TestCase([string]$name, [scriptblock]$body) {
    try {
        & $body
        $script:passed++
        Write-Host ("[PASS] {0}" -f $name)
    } catch {
        $script:failed++
        Write-Host ("[FAIL] {0} :: {1}" -f $name, $_.Exception.Message)
    }
}

try {
    New-Item -ItemType Directory -Force -Path $script:testTempRoot | Out-Null

    # --- B8.1: Static Hygiene (PS1 BOM / AST / PS7, version.txt, Easter egg, secrets) ---
    Invoke-TestCase "T01_Static_PS1_BOM_AST_And_PS7" {
        $psFiles = New-Object System.Collections.Generic.List[string]
        foreach ($d in @($repoRoot, (Join-Path $repoRoot "payload"), (Join-Path $repoRoot "payload\lib"), (Join-Path $repoRoot "tests"))) {
            if (Test-Path -LiteralPath $d) {
                Get-ChildItem -LiteralPath $d -Filter "*.ps1" -File | ForEach-Object { $psFiles.Add($_.FullName) }
            }
        }
        Assert-True ($psFiles.Count -ge 12) "Expected >=12 ps1 files, found $($psFiles.Count)"
        $ps7Kinds = @('AndAnd', 'OrOr', 'QuestionQuestion', 'QuestionQuestionEquals', 'QuestionMark', 'QuestionDot', 'QuestionLBracket')
        foreach ($f in $psFiles) {
            $b = [System.IO.File]::ReadAllBytes($f)
            Assert-True ($b.Length -ge 3 -and $b[0] -eq 0xEF -and $b[1] -eq 0xBB -and $b[2] -eq 0xBF) "Missing UTF-8 BOM: $f"
            $errs = $null
            $toks = $null
            [System.Management.Automation.Language.Parser]::ParseFile($f, [ref]$toks, [ref]$errs) | Out-Null
            Assert-Equal $errs.Count 0 "Parse errors in ${f}: $($errs -join '; ')"
            $badToks = @($toks | Where-Object { $ps7Kinds -contains $_.Kind.ToString() })
            Assert-Equal $badToks.Count 0 "PS7 operator found in $f"
        }
    }

    Invoke-TestCase "T02_Static_Version_EasterEgg_And_Secrets" {
        $verPath = Join-Path $repoRoot "payload\version.txt"
        $vb = [System.IO.File]::ReadAllBytes($verPath)
        Assert-True ($vb.Length -ge 5) "version.txt too short"
        Assert-True (-not ($vb[0] -eq 0xEF -and $vb[1] -eq 0xBB -and $vb[2] -eq 0xBF)) "version.txt must not have BOM"
        Assert-True (-not ($vb -contains 10) -and -not ($vb -contains 13)) "version.txt must not contain newlines"
        $vTxt = [System.Text.Encoding]::ASCII.GetString($vb)
        Assert-True ($vTxt -match '^\d+\.\d+\.\d+$') "Invalid version.txt format: '$vTxt'"

        $guiFiles = @(Get-ChildItem -LiteralPath (Join-Path $repoRoot "payload\src\gui") -Filter "*.cs" -File)
        Assert-True ($guiFiles.Count -ge 9) "Expected >=9 gui cs files"
        $foundNote = $false
        foreach ($gf in $guiFiles) {
            $gc = [System.IO.File]::ReadAllText($gf.FullName, [System.Text.Encoding]::UTF8)
            if ($gc.Contains("Арина иди нахуй")) { $foundNote = $true; break }
        }
        Assert-True $foundNote "Missing settingsNote string in payload/src/gui/*.cs"

        $pat1 = ("gh" + "p_[A-Za-z0-9_]{12,}")
        $pat2 = ("github_" + "pat_[A-Za-z0-9_]{12,}")
        $scanDirs = @($repoRoot, (Join-Path $repoRoot "payload"), (Join-Path $repoRoot "payload\lib"), (Join-Path $repoRoot "payload\src"), (Join-Path $repoRoot "payload\src\gui"), (Join-Path $repoRoot "tests"))
        foreach ($sd in $scanDirs) {
            if (-not (Test-Path -LiteralPath $sd)) { continue }
            Get-ChildItem -LiteralPath $sd -File | Where-Object { $_.Extension -in @('.ps1', '.cs', '.cmd', '.json', '.md', '.txt') } | ForEach-Object {
                $raw = [System.IO.File]::ReadAllText($_.FullName, [System.Text.Encoding]::UTF8)
                Assert-True ($raw -notmatch $pat1 -and $raw -notmatch $pat2) "Potential GitHub token secret in $($_.FullName)"
            }
        }
    }

    # --- Prepare isolated sandbox globals & load all 6 daemon modules cleanly ---
    $base = Join-Path $script:testTempRoot "sandbox"
    $binDir = Join-Path $repoRoot "payload\bin"
    $logDir = Join-Path $base "logs"
    $probeDir = Join-Path $base "probe"
    $xrayExe = Join-Path $binDir "xray.exe"
    $sbExe = Join-Path $binDir "sing-box.exe"
    $xrayRuntimeCfg = Join-Path $base "xray.runtime.json"
    $xrayRulesCfg = Join-Path $base "xray.rules.json"
    $xrayDirectCfg = Join-Path $repoRoot "payload\xray-direct.json"
    $sbCfg = Join-Path $repoRoot "payload\sing-box.json"
    $sbRuntimeCfg = Join-Path $base "sing-box.runtime.json"
    $hy2Cfg = Join-Path $base "hy2-relay.json"
    $xrayAccessLog = Join-Path $logDir "xray-access.log"
    $statePath = Join-Path $base "state.json"
    $subsPath = Join-Path $base "subscriptions.json"
    $tokenPath = Join-Path $base "auth.token"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    $authToken = "unit-test-token-001"
    $script:hy2Proc = $null
    New-Item -ItemType Directory -Force -Path $logDir, $probeDir | Out-Null

    function Write-DaemonLog([string]$msg) { }
    function Get-MonoSec { return ([double][System.Diagnostics.Stopwatch]::GetTimestamp()) / ([double][System.Diagnostics.Stopwatch]::Frequency) }
    function Set-AdminOnlyFileAcl([string]$filePath) { }
    function Ensure-AdminOnlyProbeDir {
        if (-not (Test-Path -LiteralPath $probeDir)) { New-Item -ItemType Directory -Force -Path $probeDir | Out-Null }
        return $probeDir
    }

    $libDir = Join-Path $repoRoot "payload\lib"
    foreach ($mod in @("core-types.ps1", "subscriptions.ps1", "hooks-tun.ps1", "config-builders.ps1", "prober.ps1", "control-api.ps1")) {
        . (Join-Path $libDir $mod)
    }

    Invoke-TestCase "T03_Modular_Lib_DotSource_Load" {
        foreach ($tName in @("UnityMeshHttpProxyShield", "UnityMeshAppProxyShield", "UnityMeshNetWatcher", "UnityMeshFastProber", "UnityMeshControlHttpServer")) {
            Assert-True ($null -ne ($tName -as [type])) "Missing C# type: $tName"
        }
        foreach ($fnName in @("Write-FileAtomicUtf8", "Read-TextWithBackupFallback", "Parse-SubscriptionUri", "Build-SubXrayOutboundObject", "Select-FastestProfileParallel", "Get-StatusJson", "Set-DaemonError", "Clear-DaemonError")) {
            Assert-True ($null -ne (Get-Command $fnName -ErrorAction SilentlyContinue)) "Missing PS function: $fnName"
        }
    }

    # Stub Get-CurrentNetworkKey locally only when querying fast tests if needed; we can test real function too!
    Invoke-TestCase "T04_AtomicIO_And_BackupRecovery" {
        $f = Join-Path $base "atomic_test.json"
        Write-FileAtomicUtf8 $f '{"v":1}' -KeepBackup
        $b1 = [System.IO.File]::ReadAllBytes($f)
        Assert-True (-not ($b1[0] -eq 0xEF -and $b1[1] -eq 0xBB -and $b1[2] -eq 0xBF)) "Write-FileAtomicUtf8 wrote BOM"
        Assert-Equal ([System.IO.File]::ReadAllText($f, $utf8NoBom)) '{"v":1}' "v1 mismatch"

        Write-FileAtomicUtf8 $f '{"v":2}' -KeepBackup
        Assert-Equal ([System.IO.File]::ReadAllText($f, $utf8NoBom)) '{"v":2}' "v2 mismatch"
        Assert-True (Test-Path -LiteralPath "$f.bak") "Missing .bak"
        Assert-Equal ([System.IO.File]::ReadAllText("$f.bak", $utf8NoBom)) '{"v":1}' ".bak mismatch"
        $tmps = @(Get-ChildItem -LiteralPath $base -Filter "atomic_test.json.tmp.*")
        Assert-Equal $tmps.Count 0 "Leftover tmp files found"

        # Corrupt primary JSON -> recover .bak
        [System.IO.File]::WriteAllText($f, "{corrupted_json", $utf8NoBom)
        $rec = Read-TextWithBackupFallback $f -ValidateJson
        Assert-Equal $rec '{"v":1}' "Did not recover .bak on corrupted JSON"

        # Missing primary -> recover .bak
        [System.IO.File]::Delete($f)
        $rec2 = Read-TextWithBackupFallback $f -ValidateJson
        Assert-Equal $rec2 '{"v":1}' "Did not recover .bak when primary missing"

        # State save/corrupt/load roundtrip
        $script:state.bypass_ru = $false
        $script:state.full_vpn = $true
        Save-State
        $script:state.bypass_ru = $true
        $script:state.full_vpn = $false
        Save-State
        [System.IO.File]::WriteAllText($statePath, "{bad", $utf8NoBom)
        Load-State
        Assert-Equal ([bool]$script:state.bypass_ru) $false "Load-State did not recover bypass_ru from .bak"
        $script:state.bypass_ru = $true
        $script:state.full_vpn = $false
        if (Test-Path -LiteralPath $statePath) { [System.IO.File]::Delete($statePath) }
        if (Test-Path -LiteralPath "$statePath.bak") { [System.IO.File]::Delete("$statePath.bak") }
    }

    Invoke-TestCase "T05_SubscriptionUri_Parsing_And_SSRF" {
        $bomStr = [char]0xFEFF + "aGVsbG8="
        $dec = ConvertFrom-SafeBase64 $bomStr
        Assert-Equal $dec "hello" "ConvertFrom-SafeBase64 BOM strip"

        $vless = Parse-SubscriptionUri "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#DE%20Test" "sub1" 0
        Assert-True ($null -ne $vless -and $vless.scheme -eq "vless" -and $vless.port -eq 443) "VLESS parse failed"

        $trojan = Parse-SubscriptionUri "trojan://pass123@example.org:443?security=tls&sni=example.org#TR1" "sub1" 1
        Assert-True ($null -ne $trojan -and $trojan.scheme -eq "trojan") "Trojan parse failed"

        $vmRaw = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes('{"v":"2","ps":"VM6","add":"[2001:db8::1]","port":"443","id":"11111111-2222-3333-4444-555555555555","aid":"0","net":"ws","tls":"tls"}'))
        $vm = Parse-SubscriptionUri ("vmess://" + $vmRaw) "sub1" 2
        Assert-True ($null -ne $vm -and $vm.scheme -eq "vmess" -and $vm.host -eq "2001:db8::1") "VMess IPv6 bracket strip failed"

        $ssCred = [Convert]::ToBase64String([System.Text.Encoding]::UTF8.GetBytes("aes-256-gcm:sec@ret"))
        $ss = Parse-SubscriptionUri ("ss://" + $ssCred + "@example.net:8388/?plugin=obfs-local#SS1") "sub1" 3
        Assert-True ($null -ne $ss -and $ss.scheme -eq "ss" -and $ss.host -eq "example.net") "SS parse failed"

        $hy2 = Parse-SubscriptionUri "hysteria2://mypw@93.184.216.34:8443/?insecure=1&obfs=salamander&obfs-password=a@b#HY1" "sub1" 4
        Assert-True ($null -ne $hy2 -and $hy2.scheme -eq "hysteria2" -and $hy2.network -eq "hy2_udp" -and $hy2.info.query["insecure"] -eq "1" -and $hy2.info.query["obfs-password"] -eq "a@b") "Hy2 parse failed"

        Assert-True (Test-IsBlockedNodeHost "127.0.0.1") "Loopback not blocked"
        Assert-True (Test-IsBlockedNodeHost "::1") "IPv6 loopback not blocked"
        Assert-True (Test-IsBlockedNodeHost "::ffff:127.0.0.1") "IPv4-mapped loopback not blocked"
        Assert-True (Test-IsBlockedNodeHost "0.0.0.0") "Any 0.0.0.0 not blocked"
        Assert-True (Test-IsBlockedNodeHost "localhost") "localhost not blocked"
        Assert-True (-not (Test-IsBlockedNodeHost "93.184.216.34")) "Public IP blocked"
        Assert-True (-not (Test-IsBlockedNodeHost "example.com")) "Public host blocked"
    }

    Invoke-TestCase "T06_ConfigBuilders_And_CoreBinaries" {
        $badVless = [ordered]@{ id = "b1"; scheme = "vless"; host = "93.184.216.34"; port = 443; uuid = "not-a-uuid"; net = "tcp"; security = "none" }
        Assert-True ($null -eq (Build-SubXrayOutboundObject $badVless "p")) "Invalid UUID VLESS should return null"

        $badReal = [ordered]@{ id = "b2"; scheme = "vless"; host = "93.184.216.34"; port = 443; uuid = "11111111-2222-3333-4444-555555555555"; net = "tcp"; security = "reality"; pbk = "" }
        Assert-True ($null -eq (Build-SubXrayOutboundObject $badReal "p")) "Empty Reality pbk should return null"

        $goodVless = Parse-SubscriptionUri "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#VL_OK" "sub1" 0
        $obOk = Build-SubXrayOutboundObject $goodVless "p-ok"
        Assert-True ($null -ne $obOk -and $obOk.tag -eq "p-ok") "Valid VLESS outbound failed"

        # Fail-closed when vpnOn=$true and no nodes
        $script:subscriptions = New-Object System.Collections.ArrayList
        $xrFail = Prepare-XrayRuntimeConfig $true
        Assert-True ($null -eq $xrFail) "Prepare-XrayRuntimeConfig should fail closed when no nodes"

        # Sing-box runtime config generation + real sing-box check
        $script:state.bypass_ru = $false
        $script:state.full_vpn = $false
        $mockPlan = [ordered]@{
            discord_on            = $true
            serein_on             = $false
            telegram_on           = $false
            full_vpn              = $false
            custom_discord_voice  = $false
            custom_telegram_cidrs = $false
            custom_domains        = @()
            cdn_proxy_domains     = @("rbxcdn.com")
            extra_cidrs           = @()
            domains               = @("discord.com")
            procs                 = @("Discord.exe")
            need_singbox          = $true
        }
        $sbGenPath = Prepare-SingBoxRuntimeConfig $mockPlan
        Assert-True (-not [string]::IsNullOrWhiteSpace($sbGenPath) -and (Test-Path -LiteralPath $sbGenPath)) "Failed generating sing-box.runtime.json"
        & $sbExe check -c $sbGenPath >$null 2>$null
        Assert-Equal $LASTEXITCODE 0 "Generated sing-box runtime config failed sing-box check"

        & $xrayExe run -test -c $xrayDirectCfg >$null 2>$null
        Assert-Equal $LASTEXITCODE 0 "xray-direct.json failed xray -test"
        & $sbExe check -c $sbCfg >$null 2>$null
        Assert-Equal $LASTEXITCODE 0 "sing-box.json failed sing-box check"
        $script:state.bypass_ru = $true
    }

    Invoke-TestCase "T07_Prober_BinarySplit_And_Cleanup" {
        $badNode = Parse-SubscriptionUri "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&flow=badflow#Bad" "sub1" 0
        Assert-True ($null -ne $badNode) "Expected parsed badNode"
        $badNode.flow = "xtls-rprx-invalid-flow"
        $res = Select-FastestProfileParallel @($badNode, $badNode) 1200 -ReturnAll
        Assert-True ($null -ne $res -and $null -eq $res.winner) "Expected null winner for poisoned invalid nodes"
        $leftovers = @(Get-ChildItem -LiteralPath $probeDir -Filter "probe_xray_multi_*")
        Assert-Equal $leftovers.Count 0 "Leftover probe_xray_multi_* files after binary-split prober"
    }

    Invoke-TestCase "T08_FastControlHttpServer_Loopback" {
        $pArr = @([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 18810, 18990))
        Assert-True ($pArr.Count -eq 1 -and $pArr[0] -gt 0) "No free ephemeral port found"
        $port = [int]$pArr[0]
        $tok = "tok-server-verify-99"

        [UnityMeshControlHttpServer]::Start($port, $tok)
        try {
            [UnityMeshControlHttpServer]::UpdateStatusSnapshot('{"vpn_enabled":false,"uptime_sec":42,"last_error_code":""}')

            $reqOk = [System.Net.HttpWebRequest]::Create("http://127.0.0.1:$port/status")
            $reqOk.Method = "GET"
            $reqOk.Proxy = $null
            $reqOk.Timeout = 1500
            $reqOk.Headers.Add("X-UnityMesh-Token", $tok)
            $swGet = [System.Diagnostics.Stopwatch]::StartNew()
            $respOk = [System.Net.HttpWebResponse]$reqOk.GetResponse()
            $sr = New-Object System.IO.StreamReader($respOk.GetResponseStream(), $utf8NoBom)
            $body = $sr.ReadToEnd()
            $sr.Close()
            $respOk.Close()
            $swGet.Stop()
            Assert-True ($body.Contains('"uptime_sec":42')) "Unexpected /status body: $body"
            Assert-True ($swGet.ElapsedMilliseconds -lt 300) "Slow /status snapshot: $($swGet.ElapsedMilliseconds)ms"

            foreach ($badHdr in @("", "wrong-token")) {
                $reqBad = [System.Net.HttpWebRequest]::Create("http://127.0.0.1:$port/status")
                $reqBad.Method = "GET"
                $reqBad.Proxy = $null
                $reqBad.Timeout = 1500
                if ($badHdr -ne "") { $reqBad.Headers.Add("X-UnityMesh-Token", $badHdr) }
                $code403 = 0
                try {
                    $null = $reqBad.GetResponse()
                } catch [System.Net.WebException] {
                    if ($_.Exception.Response) {
                        $code403 = [int]([System.Net.HttpWebResponse]$_.Exception.Response).StatusCode
                        $_.Exception.Response.Close()
                    }
                }
                Assert-Equal $code403 403 "Expected 403 on bad/missing token ($badHdr)"
            }
            Assert-Equal ([UnityMeshControlHttpServer]::PendingCount) 0 "Bad token must not enqueue"

            # Raw TcpClient test for queued POST /vpn/reconnect without blocking single-thread PS
            $tcpPost = New-Object System.Net.Sockets.TcpClient("127.0.0.1", $port)
            $tcpPost.ReceiveTimeout = 2000
            $ns = $tcpPost.GetStream()
            $rawPost = "POST /vpn/reconnect HTTP/1.1`r`nHost: 127.0.0.1`r`nX-UnityMesh-Token: $tok`r`nContent-Length: 10`r`n`r`n{`"ok`":123}"
            $rawBytes = [System.Text.Encoding]::ASCII.GetBytes($rawPost)
            $ns.Write($rawBytes, 0, $rawBytes.Length)
            $ns.Flush()

            $dl = [DateTime]::UtcNow.AddSeconds(2)
            $preq = $null
            while ([DateTime]::UtcNow -lt $dl) {
                if ([UnityMeshControlHttpServer]::TryDequeue([ref]$preq)) { break }
                Start-Sleep -Milliseconds 10
            }
            Assert-True ($null -ne $preq) "POST /vpn/reconnect was not enqueued"
            Assert-Equal $preq.Method "POST" "Method mismatch"
            Assert-Equal $preq.Path "/vpn/reconnect" "Path mismatch"
            Assert-Equal $preq.Body '{"ok":123}' "Body mismatch"
            [UnityMeshControlHttpServer]::SendJsonResponse($preq.Client, 200, "OK", '{"queued_handled":true}')
            $preq.Client.Close()

            $rdr = New-Object System.IO.StreamReader($ns, $utf8NoBom)
            $postResp = $rdr.ReadToEnd()
            $tcpPost.Close()
            Assert-True ($postResp.Contains("200 OK") -and $postResp.Contains('"queued_handled":true')) "POST response mismatch: $postResp"
        } finally {
            [UnityMeshControlHttpServer]::Stop()
        }
    }

    Invoke-TestCase "T09_StructuredError_And_DnsRttCache" {
        $guiExe = Join-Path $repoRoot "payload\UnityMeshVPN.exe"
        $asm = [System.Reflection.Assembly]::LoadFrom($guiExe)
        $mwType = $asm.GetType("UnityMeshVPNApp.MainWindow")
        $mParse = $mwType.GetMethod("ParseStatusJsonPublic", [System.Reflection.BindingFlags]"Public,Static")

        Set-DaemonError "xray_exited_early" "line1`r`nline2"
        $sj = Get-StatusJson -UseCachedSocks
        $stObj = $mParse.Invoke($null, @($sj))
        Assert-Equal $stObj.LastErrorCode "xray_exited_early" "LastErrorCode mismatch"
        Assert-Equal $stObj.LastErrorDetail "line1 line2" "LastErrorDetail CR/LF sanitize mismatch"

        Clear-DaemonError
        $sj2 = Get-StatusJson -UseCachedSocks
        $stObj2 = $mParse.Invoke($null, @($sj2))
        Assert-Equal $stObj2.LastErrorCode "" "LastErrorCode should clear"

        # Bounded UDP batch call
        $swDns = [System.Diagnostics.Stopwatch]::StartNew()
        $dnsIps = @([UnityMeshFastProber]::ResolveIpv4UdpBatch([string[]]@("localhost"), "127.0.0.1", 250))
        $swDns.Stop()
        Assert-True ($swDns.ElapsedMilliseconds -lt 1200) "ResolveIpv4UdpBatch exceeded timeout budget"

        # Warm TCP RTT cache + ForceProbe bypass
        $lPort = ([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 18991, 19090))[0]
        $probeListen = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, $lPort)
        $probeListen.Start()
        try {
            $script:tcpRttCache = @{}
            $n = [ordered]@{ id = "n1"; host = "127.0.0.1"; port = [int]$lPort; network = "tcp"; rtt_ms = -1 }
            $r1 = Test-NodesTcpFast @($n) 800
            Assert-True ([int]$r1["n1"] -gt 0) "Expected positive RTT on open loopback socket"
        } finally {
            $probeListen.Stop()
        }
        # Socket is now closed, but non-forced Test-NodesTcpFast should hit warm 180s cache
        $n.rtt_ms = -1
        $rCached = Test-NodesTcpFast @($n) 300
        Assert-True ([int]$rCached["n1"] -gt 0) "Expected warm RTT cache hit"

        # ForceProbe should bypass cache and see closed port (-1)
        $rForced = Test-NodesTcpFast @($n) 300 -ForceProbe
        Assert-Equal ([int]$rForced["n1"]) -1 "Expected -ForceProbe to bypass warm cache and return -1"
    }

    Invoke-TestCase "T10_Compiled_EXEs_Reflection" {
        $guiExe = Join-Path $repoRoot "payload\UnityMeshVPN.exe"
        $svcExe = Join-Path $repoRoot "payload\UnityMeshService.exe"
        Assert-True (Test-Path -LiteralPath $guiExe) "Missing UnityMeshVPN.exe"
        Assert-True (Test-Path -LiteralPath $svcExe) "Missing UnityMeshService.exe"

        $asmGui = [System.Reflection.Assembly]::LoadFrom($guiExe)
        $mwType = $asmGui.GetType("UnityMeshVPNApp.MainWindow")
        $flags = [System.Reflection.BindingFlags]"Public,NonPublic,Static,Instance"
        foreach ($mName in @("ParseStatusJsonPublic", "RedactSensitiveText", "BuildInlineUninstallFallbackScript", "AnyVisualAnimRunning", "FormatDaemonErrorMessage")) {
            Assert-True ($null -ne $mwType.GetMethod($mName, $flags)) "Missing MainWindow method: $mName"
        }
        $mRed = $mwType.GetMethod("RedactSensitiveText", $flags)
        $redOut = $mRed.Invoke($null, @("vless://11111111-2222-3333-4444-555555555555@example.com:443#x"))
        Assert-True ($redOut.Contains("REDACTED")) "RedactSensitiveText did not redact VLESS URI"

        $mUn = $mwType.GetMethod("BuildInlineUninstallFallbackScript", $flags)
        Assert-True (($mUn.Invoke($null, @())).Contains("UnityMeshVPN")) "Uninstall fallback script check failed"

        $dsType = $asmGui.GetType("UnityMeshVPNApp.DaemonStatus")
        Assert-True ($null -ne $dsType.GetField("LastErrorCode")) "Missing DaemonStatus.LastErrorCode"
        Assert-True ($null -ne $dsType.GetField("LastErrorDetail")) "Missing DaemonStatus.LastErrorDetail"

        $asmSvc = [System.Reflection.Assembly]::LoadFrom($svcExe)
        Assert-True ($null -ne $asmSvc.EntryPoint) "UnityMeshService.exe missing EntryPoint"
    }
} finally {
    if (Test-Path -LiteralPath $script:testTempRoot) {
        try { [System.IO.Directory]::Delete($script:testTempRoot, $true) } catch {}
    }
}

$swAll.Stop()
Write-Host ("SUMMARY: PASSED={0} FAILED={1} ELAPSED_MS={2}" -f $script:passed, $script:failed, $swAll.ElapsedMilliseconds)
if ($script:failed -gt 0) { exit 1 }
exit 0
