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

    Invoke-TestCase "T11_AI_Bypass_Xray_SingBox_Browsers" {
        # 1. Authoritative AI bypass list & helper checks (positive + negative)
        Assert-True ($null -ne $script:aiBypassDomains -and $script:aiBypassDomains.Count -ge 25) "Missing or incomplete aiBypassDomains list"
        $requiredAiHosts = @(
            "gemini.google.com", "bard.google.com", "gemini.google", "gemini.gstatic.com", "geminiweb-pa.clients6.google.com",
            "aistudio.google.com", "ai.studio", "makersuite.google.com", "alkalimakersuite-pa.clients6.google.com", "generativelanguage.googleapis.com", "ai.google.dev",
            "chatgpt.com", "api.chatgpt.com", "openai.com", "auth.openai.com", "api.openai.com", "oaistatic.com", "cdn.oaistatic.com", "oaiusercontent.com", "files.oaiusercontent.com", "chatgpt.livekit.cloud",
            "claude.ai", "api.claude.ai", "anthropic.com", "api.anthropic.com", "claude.com", "platform.claude.com", "claudeusercontent.com", "bridge.claudeusercontent.com",
            "notebooklm.google.com", "notebooklm.google", "notebook.google.com", "notebook.google", "notebooklm-pa.googleapis.com",
            "labs.google", "labs.google.com", "flow.google.com", "aisandbox-pa.googleapis.com", "aisandbox-pa-webchannel.clients6.google.com"
        )
        foreach ($h in $requiredAiHosts) {
            Assert-True (Test-IsAiBypassDomain $h) "Expected AI host to match bypass: $h"
        }

        $mustStayProxied = @(
            "youtube.com", "www.youtube.com", "googlevideo.com", "rr1---sn.googlevideo.com", "i.ytimg.com", "yt3.ggpht.com",
            "google.com", "www.google.com", "accounts.google.com", "mail.google.com", "drive.google.com", "docs.google.com",
            "play.google.com", "googleapis.com", "ajax.googleapis.com", "fonts.googleapis.com", "gstatic.com", "www.gstatic.com",
            "clients6.google.com", "signaler-pa.clients6.google.com", "cloudcode-pa.googleapis.com", "daily-cloudcode-pa.googleapis.com"
        )
        foreach ($pHost in $mustStayProxied) {
            Assert-True (-not (Test-IsAiBypassDomain $pHost)) "Broad/non-AI host must NOT be bypassed: $pHost"
        }

        # 2. Xray routing rules in BOTH Split-VPN and Full VPN (and bypass_ru=$false)
        $origFull = [bool]$script:state.full_vpn
        $origBypassRu = [bool]$script:state.bypass_ru
        $origCustDirect = @($script:state.custom_direct_domains)
        $origCustProxy = @($script:state.custom_proxy_domains)
        $origSubs = $script:subscriptions
        $origActProf = $script:state.active_profile
        try {
            $script:state.custom_direct_domains = @()
            $script:state.custom_proxy_domains = @("youtube.com", "chatgpt.com")
            foreach ($fullFlag in @($false, $true)) {
                $script:state.full_vpn = $fullFlag
                $script:state.bypass_ru = $false
                $rJson = Build-XrayRoutingRules @("in-browser-chrome", "in-singbox") @() $true
                $rObj = $rJson | ConvertFrom-Json
                $aiRuleIdx = -1
                $proxyRuleIdx = -1
                $aiRuleDoms = @()
                for ($i = 0; $i -lt $rObj.rules.Count; $i++) {
                    $rl = $rObj.rules[$i]
                    if ($rl.outboundTag -eq "direct" -and $rl.domain -and ($rl.domain -contains "domain:gemini.google.com")) {
                        $aiRuleIdx = $i
                        $aiRuleDoms = @($rl.domain)
                    }
                    if ($rl.outboundTag -eq "proxy" -and $rl.inboundTag -and (-not $rl.domain) -and $proxyRuleIdx -lt 0) {
                        $proxyRuleIdx = $i
                    }
                }
                Assert-True ($aiRuleIdx -ge 0) "Missing AI direct rule in Xray routing (full_vpn=$fullFlag)"
                Assert-True ($proxyRuleIdx -gt $aiRuleIdx) "AI direct rule must precede catch-all proxy rule (full_vpn=$fullFlag)"
                foreach ($mustDom in @("domain:gemini.google.com", "domain:bard.google.com", "domain:aistudio.google.com", "domain:generativelanguage.googleapis.com", "domain:chatgpt.com", "domain:openai.com", "domain:oaistatic.com", "domain:oaiusercontent.com", "domain:claude.ai", "domain:anthropic.com", "domain:claude.com", "domain:notebooklm.google.com", "domain:notebooklm.google", "domain:labs.google", "domain:flow.google.com", "domain:aisandbox-pa.googleapis.com")) {
                    Assert-True ($aiRuleDoms -contains $mustDom) "Xray AI direct rule missing $mustDom (full_vpn=$fullFlag)"
                }
                foreach ($forbidDom in @("domain:google.com", "domain:googleapis.com", "domain:youtube.com", "domain:gstatic.com", "domain:clients6.google.com")) {
                    Assert-True ($aiRuleDoms -notcontains $forbidDom) "Xray AI direct rule contains overly broad domain $forbidDom"
                }
            }

            # Verify Prepare-XrayRuntimeConfig passes real xray -test and has local DNS rule for AI domains
            $testSubNode = Parse-SubscriptionUri "vless://11111111-2222-3333-4444-555555555555@93.184.216.34:443?type=xhttp&security=tls&sni=example.com&fp=chrome#AI_Test" "sub_ai" 0
            $script:subscriptions = New-Object System.Collections.ArrayList
            [void]$script:subscriptions.Add([ordered]@{ id = "sub_ai"; name = "Test"; url = "https://example.com"; nodes = @($testSubNode) })
            $script:state.active_profile = $testSubNode.id
            $script:state.full_vpn = $false
            $script:state.bypass_ru = $false
            $xrPath = Prepare-XrayRuntimeConfig $true
            Assert-True (-not [string]::IsNullOrWhiteSpace($xrPath) -and (Test-Path -LiteralPath $xrPath)) "Prepare-XrayRuntimeConfig failed"
            $xrObj = ([System.IO.File]::ReadAllText($xrPath, $utf8NoBom)) | ConvertFrom-Json
            $hasAiDns = $false
            foreach ($ds in $xrObj.dns.servers) {
                if ($ds.domains -and ($ds.domains -contains "domain:gemini.google.com") -and ($ds.domains -contains "domain:chatgpt.com")) {
                    $hasAiDns = $true
                    Assert-Equal ([bool]$ds.skipFallback) $true "Xray AI local DNS server must set skipFallback=true so non-AI blocked domains never fall back to local ISP DNS"
                }
            }
            Assert-True $hasAiDns "Xray runtime DNS missing local resolution rule for AI bypass domains"
            & $xrayExe run -test -c $xrPath >$null 2>$null
            Assert-Equal $LASTEXITCODE 0 "Generated xray.runtime.json with AI bypass failed xray -test"

            # 3. sing-box runtime config (Split Mini-TUN + Full VPN) & Get-ActiveTunPlan exclusion
            foreach ($fullFlag in @($false, $true)) {
                $script:state.full_vpn = $fullFlag
                $script:state.bypass_ru = $false
                $planSb = [ordered]@{
                    discord_on            = $true
                    serein_on             = $false
                    telegram_on           = $false
                    full_vpn              = $fullFlag
                    custom_discord_voice  = $false
                    custom_telegram_cidrs = $false
                    custom_domains        = @()
                    cdn_proxy_domains     = @("rbxcdn.com")
                    extra_cidrs           = @()
                    domains               = @("discord.com")
                    procs                 = @("Discord.exe")
                    need_singbox          = $true
                }
                $sbPath = Prepare-SingBoxRuntimeConfig $planSb
                Assert-True (-not [string]::IsNullOrWhiteSpace($sbPath) -and (Test-Path -LiteralPath $sbPath)) "Prepare-SingBoxRuntimeConfig failed (full_vpn=$fullFlag)"
                $sbObj = ([System.IO.File]::ReadAllText($sbPath, $utf8NoBom)) | ConvertFrom-Json
                $hasAiRoute = $false
                $hasAgProc = $false
                foreach ($rr in $sbObj.route.rules) {
                    if ($rr.outbound -eq "direct" -and $rr.domain_suffix -and ($rr.domain_suffix -contains "gemini.google.com") -and ($rr.domain_suffix -contains "chatgpt.com") -and ($rr.domain_suffix -contains "claude.ai") -and ($rr.domain_suffix -contains "labs.google") -and ($rr.domain_suffix -contains "notebooklm.google.com") -and ($rr.domain_suffix -contains "aistudio.google.com")) {
                        Assert-True ($rr.domain_suffix -notcontains "google.com" -and $rr.domain_suffix -notcontains "googleapis.com" -and $rr.domain_suffix -notcontains "youtube.com") "sing-box AI direct rule too broad"
                        $hasAiRoute = $true
                    }
                    if ($rr.outbound -eq "direct" -and $rr.process_name -and ($rr.process_name -contains "ag_unlocker.exe") -and ($rr.process_name -contains "ag_dns.exe") -and ($rr.process_name -contains "ag_launch.exe")) {
                        $hasAgProc = $true
                    }
                }
                Assert-True $hasAiRoute "sing-box missing AI direct route rule (full_vpn=$fullFlag)"
                Assert-True $hasAgProc "sing-box missing ag_unlocker.exe/ag_dns.exe/ag_launch.exe direct process rule (full_vpn=$fullFlag)"
                $hasSbAiDns = $false
                foreach ($dr in $sbObj.dns.rules) {
                    if ($dr.server -eq "dns-local" -and $dr.domain_suffix -and ($dr.domain_suffix -contains "gemini.google.com") -and ($dr.domain_suffix -contains "chatgpt.com")) {
                        $hasSbAiDns = $true
                    }
                }
                Assert-True $hasSbAiDns "sing-box missing dns-local rule for AI bypass domains (full_vpn=$fullFlag)"
                & $sbExe check -c $sbPath >$null 2>$null
                Assert-Equal $LASTEXITCODE 0 "Generated sing-box.runtime.json (full_vpn=$fullFlag) failed sing-box check"
            }

            # Get-ActiveTunPlan must exclude AI bypass domains even if in custom_proxy_domains
            $script:state.full_vpn = $false
            $script:state.custom_proxy_domains = @("youtube.com", "chatgpt.com", "gemini.google.com", "generativelanguage.googleapis.com")
            $tunPlan = Get-ActiveTunPlan
            Assert-True ($tunPlan.domains -contains "youtube.com") "Non-AI custom_proxy_domain youtube.com should stay in TUN plan"
            Assert-True ($tunPlan.domains -notcontains "chatgpt.com") "chatgpt.com must not enter TUN/NRPT plan"
            Assert-True ($tunPlan.domains -notcontains "gemini.google.com") "gemini.google.com must not enter TUN/NRPT plan"
            Assert-True ($tunPlan.domains -notcontains "generativelanguage.googleapis.com") "generativelanguage.googleapis.com must not enter TUN/NRPT plan"

            # 4. Chromium ProxyBypassList + Full-VPN Chrome policy suspension + Gecko no_proxies_on
            $chBypass = Get-ChromiumProxyBypassList ","
            Assert-True ($chBypass.Contains("127.0.0.0/8") -and $chBypass.Contains("[::1]")) "Chromium bypass must include 127.0.0.0/8 (for ag_dns 127.65.71.x) and [::1]"
            Assert-True ($chBypass.Contains("gemini.google.com") -and $chBypass.Contains("*.gemini.google.com")) "Chromium bypass missing gemini.google.com wildcard pair"
            Assert-True ($chBypass.Contains("chatgpt.com") -and $chBypass.Contains("*.chatgpt.com") -and $chBypass.Contains("openai.com") -and $chBypass.Contains("*.openai.com")) "Chromium bypass missing ChatGPT/OpenAI"
            Assert-True ($chBypass.Contains("claude.ai") -and $chBypass.Contains("*.claude.ai") -and $chBypass.Contains("anthropic.com") -and $chBypass.Contains("*.anthropic.com")) "Chromium bypass missing Claude/Anthropic"
            Assert-True ($chBypass.Contains("notebooklm.google.com") -and $chBypass.Contains("aistudio.google.com") -and $chBypass.Contains("labs.google") -and $chBypass.Contains("flow.google.com") -and $chBypass.Contains("aisandbox-pa.googleapis.com")) "Chromium bypass missing NotebookLM/AI Studio/Flow"
            Assert-True (-not ($chBypass -match '(^|,)(\*\.)?(google\.com|googleapis\.com|youtube\.com)(,|$)')) "Chromium bypass contains broad Google/YouTube domain"

            foreach ($extraAi in @("robinfrontend-pa.googleapis.com", "proactivebackend-pa.googleapis.com", "alkalicore-pa.clients6.google.com", "openai-api.arkoselabs.com", "claudemcpcontent.com", "notebooklm-pa.clients6.google.com", "aisandbox-pa.clients6.google.com", "flow.google")) {
                Assert-True (Test-IsAiBypassDomain $extraAi) "Missing specific AI subrequest domain: $extraAi"
            }
            Assert-True (-not (Test-IsAiBypassDomain "arkoselabs.com")) "Must not bypass broad arkoselabs.com"

            $splitPol = Get-DesiredChromiumProxyPolicy 10820 $false
            Assert-True (-not [string]::IsNullOrWhiteSpace($splitPol)) "Expected ProxySettings JSON in Split-VPN"
            $splitPolObj = $splitPol | ConvertFrom-Json
            Assert-Equal $splitPolObj.ProxyMode "fixed_servers" "Split-VPN ProxyMode mismatch"
            Assert-Equal $splitPolObj.ProxyServer "socks5://127.0.0.1:10820" "Split-VPN ProxyServer mismatch"
            Assert-True ($splitPolObj.ProxyBypassList.Contains("gemini.google.com")) "Split-VPN ProxyBypassList missing AI bypass"

            $fullPol = Get-DesiredChromiumProxyPolicy 10820 $true
            Assert-Equal $fullPol "" "Full VPN must suspend Chromium ProxySettings so chrome.proxy stays free for AI Unlocker"

            $geckoNoProxy = Get-GeckoNoProxiesOn
            Assert-True ($geckoNoProxy.Contains("127.0.0.0/8")) "Gecko no_proxies_on missing 127.0.0.0/8"
            Assert-True ($geckoNoProxy.Contains("chatgpt.com, .chatgpt.com") -and $geckoNoProxy.Contains("gemini.google.com, .gemini.google.com") -and $geckoNoProxy.Contains("claude.ai, .claude.ai") -and $geckoNoProxy.Contains("notebooklm.google.com, .notebooklm.google.com") -and $geckoNoProxy.Contains("labs.google, .labs.google") -and $geckoNoProxy.Contains("aistudio.google.com, .aistudio.google.com")) "Gecko no_proxies_on must list both apex and leading-dot for AI domains"
            Assert-True (-not $geckoNoProxy.Contains("*")) "Gecko no_proxies_on must not contain '*' wildcards"

            # 5. Exact C# <-> PS1 AI bypass domain parity check
            $guiAppsCs = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\src\gui\MainWindow.Apps.cs"), [System.Text.Encoding]::UTF8)
            $mCsArr = [regex]::Match($guiAppsCs, '(?s)AiBypassDomains\s*=\s*new\s+string\[\]\s*\{(.*?)\};')
            Assert-True $mCsArr.Success "Could not find AiBypassDomains array in MainWindow.Apps.cs"
            $csDomains = @([regex]::Matches($mCsArr.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value.ToLowerInvariant() } | Sort-Object -Unique)
            $psDomains = @($script:aiBypassDomains | ForEach-Object { ([string]$_).ToLowerInvariant() } | Sort-Object -Unique)
            Assert-Equal ($csDomains -join ",") ($psDomains -join ",") "MainWindow.Apps.cs AiBypassDomains drifted out of sync with subscriptions.ps1"
        } finally {
            $script:state.full_vpn = $origFull
            $script:state.bypass_ru = $origBypassRu
            $script:state.custom_direct_domains = $origCustDirect
            $script:state.custom_proxy_domains = $origCustProxy
            $script:subscriptions = $origSubs
            $script:state.active_profile = $origActProf
        }
    }

    Invoke-TestCase "T12_Chrome_Add_Remove_ReAdd_And_Watchdog_Perf" {
        $origApps = @($script:state.apps)
        $origIgnored = @($script:state.ignored_exes)
        $origVpnEnabled = $script:vpnEnabled
        $origVpnStarting = $script:vpnStarting
        try {
            $fakeAppsRoot = Join-Path $script:testTempRoot "fakeapps"
            $fakeChromeDir = Join-Path $fakeAppsRoot "FakeProgFiles\Google\Chrome\Application"
            $fakeChromeDir86 = Join-Path $fakeAppsRoot "FakeProgFiles86\Google\Chrome\Application"
            New-Item -ItemType Directory -Force -Path $fakeChromeDir, $fakeChromeDir86 | Out-Null
            $fakeChromeExe = Join-Path $fakeChromeDir "chrome.exe"
            $fakeChromeExe86 = Join-Path $fakeChromeDir86 "chrome.exe"
            [System.IO.File]::WriteAllBytes($fakeChromeExe, [System.Text.Encoding]::ASCII.GetBytes("MZ_FAKE_CHROME_WITH_api.openai.com_STRING"))
            [System.IO.File]::WriteAllBytes($fakeChromeExe86, [System.Text.Encoding]::ASCII.GetBytes("MZ_FAKE_CHROME_86"))

            # 1. Resolve-CustomAppPreset must NEVER binary-scan known browsers
            $brPreset = Resolve-CustomAppPreset $fakeChromeExe
            Assert-True ($null -eq $brPreset) "Resolve-CustomAppPreset must return null for browsers (must not scan chrome.exe)"

            # Non-browser scan caching check
            $fakeAppExe = Join-Path $fakeAppsRoot "custom-ai-client.exe"
            [System.IO.File]::WriteAllBytes($fakeAppExe, [System.Text.Encoding]::ASCII.GetBytes("MZ_APP_api.twitch.tv_BIN"))
            $p1 = Scan-ExeForEcosystemDomains $fakeAppExe
            Assert-True ($null -ne $p1 -and $p1.domains.Contains("twitch.tv")) "Expected scan match for non-browser exe"
            $p2 = Scan-ExeForEcosystemDomains $fakeAppExe
            Assert-True ($null -ne $p2 -and $p2.domains.Contains("twitch.tv")) "Expected cached scan hit"

            # 2. Fast Win32 IPv4 default route metrics (< 200ms vs 2000-3400ms Get-NetRoute)
            $swRt = [System.Diagnostics.Stopwatch]::StartNew()
            $rtMap = [UnityMeshFastProber]::GetDefaultIpv4RouteMetrics()
            $swRt.Stop()
            Assert-True ($null -ne $rtMap) "GetDefaultIpv4RouteMetrics returned null"
            Assert-True ($swRt.ElapsedMilliseconds -lt 250) "GetDefaultIpv4RouteMetrics too slow: $($swRt.ElapsedMilliseconds)ms"

            # 3. Add -> Duplicate Add -> Remove -> Re-Add Google Chrome via Invoke-ControlRoute (zero live side effects)
            $script:state.apps = @(New-DefaultApps $true)
            $script:state.ignored_exes = @($fakeChromeExe86.ToLowerInvariant())
            $script:vpnEnabled = $true
            $script:vpnStarting = $false

            $counters = [ordered]@{ xray = 0; singbox = 0; applyBrowser = 0; removeBrowser = 0; shield = 0; webview = 0; lastStatus = 0; lastBody = "" }
            function Send-HttpResponse($client, [int]$statusCode, [string]$statusText, [string]$jsonBody) { $counters.lastStatus = $statusCode; $counters.lastBody = $jsonBody }
            function Start-Xray([bool]$vpnOn) { $counters.xray++; return $true }
            function Sync-SingBoxAndNrpt { $counters.singbox++ }
            function Apply-BrowserAutoConfig($app) { $counters.applyBrowser++ }
            function Remove-BrowserAutoConfig($app) { $counters.removeBrowser++ }
            function Sync-WebViewProxyPolicies { $counters.webview++ }
            function Sync-AppProxyShieldPorts { $counters.shield++ }
            function Flush-SystemDnsCache { }

            $addBody = ('{{"name":"Google Chrome","exe":"{0}","mode":"chromium_policy","domains":""}}' -f (Escape-JsonAscii $fakeChromeExe))
            Invoke-ControlRoute $null "POST" "/apps/add" $addBody
            Assert-Equal $counters.lastStatus 200 "POST /apps/add Chrome HTTP status"
            $chromeApps = @($script:state.apps | Where-Object { $_.exe -eq $fakeChromeExe })
            Assert-Equal $chromeApps.Count 1 "Expected exactly 1 Chrome app after add"
            Assert-Equal $chromeApps[0].id "browser-chrome" "Manual Chrome add should use canonical id 'browser-chrome'"
            Assert-Equal $chromeApps[0].mode "chromium_policy" "Chrome mode must be chromium_policy"
            Assert-Equal $chromeApps[0].domains "" "Chrome must not have Mini-TUN domains"
            Assert-Equal $counters.singbox 0 "Adding chromium_policy browser with empty domains must NOT restart sing-box/NRPT"
            Assert-Equal $counters.applyBrowser 1 "Expected Apply-BrowserAutoConfig once on add"
            Assert-Equal $script:state.ignored_exes.Count 0 "Adding Chrome must clear matching chrome ignored_exes entry even from alternate path"

            # Duplicate add via alternate Chrome path must NOT create a duplicate entry or restart sing-box
            $addDupBody = ('{{"name":"Google Chrome","exe":"{0}","mode":"proxy_env","domains":""}}' -f (Escape-JsonAscii $fakeChromeExe86))
            Invoke-ControlRoute $null "POST" "/apps/add" $addDupBody
            Assert-Equal $counters.lastStatus 200 "Duplicate POST /apps/add status"
            $allChromes = @($script:state.apps | Where-Object { ([string]$_.id).StartsWith("browser-chrome") -or ([string]$_.exe) -like "*chrome.exe" })
            Assert-Equal $allChromes.Count 1 "Duplicate Chrome add must not create second entry"
            Assert-Equal $allChromes[0].mode "chromium_policy" "Duplicate Chrome reactivate must preserve chromium_policy mode"
            Assert-Equal $counters.singbox 0 "Duplicate Chrome add must NOT restart sing-box/NRPT"

            # Remove Chrome
            Invoke-ControlRoute $null "POST" "/apps/remove" '{"id":"browser-chrome"}'
            Assert-Equal $counters.lastStatus 200 "POST /apps/remove Chrome status"
            Assert-Equal (@($script:state.apps | Where-Object { $_.id -eq "browser-chrome" }).Count) 0 "Chrome should be removed"
            Assert-Equal $counters.removeBrowser 1 "Expected Remove-BrowserAutoConfig on remove"
            Assert-Equal $counters.singbox 0 "Removing chromium_policy browser must NOT restart sing-box/NRPT"
            Assert-True ($script:state.ignored_exes.Count -ge 1) "Removed Chrome should be added to ignored_exes"

            # Re-add Chrome cleanly
            Invoke-ControlRoute $null "POST" "/apps/add" $addBody
            Assert-Equal $counters.lastStatus 200 "Re-add Chrome status"
            $reAdded = @($script:state.apps | Where-Object { $_.id -eq "browser-chrome" })
            Assert-Equal $reAdded.Count 1 "Re-added Chrome should reuse canonical id browser-chrome"
            Assert-Equal $counters.singbox 0 "Re-adding Chrome must NOT restart sing-box/NRPT"

            # 4. Invoke-AppAutoFix must verify missing backend port & restart Xray if needed, and return live full_vpn state
            $counters.xray = 0
            $counters.singbox = 0
            function Test-PortListening([int]$port) { return $false }
            $origFixFull = [bool]$script:state.full_vpn
            try {
                $script:state.full_vpn = $true
                $fixRaw = Invoke-AppAutoFix $reAdded[0]
                $fixObj = $fixRaw | ConvertFrom-Json
                Assert-True ([bool]$fixObj.ok) "Invoke-AppAutoFix should return ok=true"
                Assert-True ($null -ne $fixObj.PSObject.Properties["full_vpn"] -and [bool]$fixObj.full_vpn -eq $true) "Invoke-AppAutoFix must include live full_vpn=true in JSON response"
                Assert-True ($counters.xray -ge 1) "Invoke-AppAutoFix must restart Xray when app backend port is not listening"
                Assert-Equal $counters.singbox 0 "Invoke-AppAutoFix for chromium_policy browser with no CIDRs must not restart sing-box"
            } finally {
                $script:state.full_vpn = $origFixFull
            }

            # 4b. Diagnose-AppTraffic must treat 127.0.0.0/8 (e.g., AI Unlocker ag_dns 127.65.71.1:443) as loopback, not external direct leak
            function Get-CimInstance { return @( [PSCustomObject]@{ ProcessId = 42424; ExecutablePath = $fakeChromeExe } ) }
            function Get-NetTCPConnection {
                return @(
                    [PSCustomObject]@{ State = "Established"; LocalAddress = "127.0.0.1"; RemoteAddress = "127.0.0.1"; RemotePort = [int]$reAdded[0].port },
                    [PSCustomObject]@{ State = "Established"; LocalAddress = "127.0.0.1"; RemoteAddress = "127.65.71.1"; RemotePort = 443 }
                )
            }
            function Get-NetUDPEndpoint { return @() }
            $diagRaw = Diagnose-AppTraffic $reAdded[0]
            $diagObj = $diagRaw | ConvertFrom-Json
            Assert-Equal ([int]$diagObj.via_proxy) 1 "Diagnose-AppTraffic should count proxy socket"
            Assert-Equal ([int]$diagObj.direct) 0 "Diagnose-AppTraffic must NOT count 127.65.71.1:443 (127.0.0.0/8 loopback) as external direct leak"
            Assert-Equal ([string]$diagObj.status) "ok" "Diagnose-AppTraffic should report ok when only proxy + 127.65.71.x sockets exist"

            # 4c. POST /apps/add duplicate reactivate must migrate legacy app-<ts> browser ID to browser-chrome and restart Xray (inbound tag changed)
            $counters.xray = 0
            $counters.singbox = 0
            $script:state.apps = @(New-DefaultApps $true) + @(
                [ordered]@{ id = "app-1797535410172"; name = "Google Chrome"; exe = $fakeChromeExe; mode = "chromium_policy"; port = 10820; http_port = 10920; enabled = $true; builtin = $false; domains = ""; extra_cidrs = "" }
            )
            function Test-PortListening([int]$port) { return $true }
            function Hot-UpdateXrayRouting { return $true }
            Invoke-ControlRoute $null "POST" "/apps/add" $addBody
            Assert-Equal $counters.lastStatus 200 "Duplicate POST /apps/add legacy Chrome migration HTTP status"
            $migLegacy = @($script:state.apps | Where-Object { $_.exe -eq $fakeChromeExe })
            Assert-Equal $migLegacy.Count 1 "Legacy duplicate Chrome add must remain single entry"
            Assert-Equal $migLegacy[0].id "browser-chrome" "Duplicate POST /apps/add must migrate legacy app-<ts> browser ID to browser-chrome"
            Assert-True ($counters.xray -ge 1) "Migrating legacy browser ID on duplicate add must restart Xray to register new inbound tag"
            Assert-Equal $counters.singbox 0 "Migrating legacy Chrome ID must NOT restart sing-box/NRPT"

            # 5. Health probe stall-artifact guard (Test-IsHealthProbeStallArtifact)
            Assert-True (Test-IsHealthProbeStallArtifact 158197 6.0 0.1) "158197ms on 6s probe must be detected as loop-stall artifact"
            Assert-True (Test-IsHealthProbeStallArtifact 6166 4.0 3.5) "High wall jump must be detected as loop-stall artifact"
            Assert-True (-not (Test-IsHealthProbeStallArtifact 1200 4.0 0.1)) "Real 1200ms latency on 4s probe must NOT be ignored"

            # 6. Start-Hy2Relay reuse guard & ForceRestart plumbing on transport recovery
            $origHy2Proc = $script:hy2Proc
            $origHy2CfgJson = $script:hy2ActiveConfigJson
            try {
                $hy2Prof = Parse-SubscriptionUri "hysteria2://testpass@93.184.216.34:8443/?sni=example.com#HY_Reuse" "sub_hy" 0
                $hy2Json = Build-Hy2SingBoxConfigJson $hy2Prof 10895 0
                $fakeLiveProc = New-Object PSObject -Property @{ HasExited = $false; Id = 999999 }
                $script:hy2Proc = $fakeLiveProc
                $script:hy2ActiveConfigJson = $hy2Json
                $hy2Ref = @{ stops = 0 }
                function Stop-Hy2Relay { $hy2Ref.stops++; $script:hy2ActiveConfigJson = "" }
                function Test-PortListening([int]$port) { return ($port -eq 10895) }
                $reused = Start-Hy2Relay $hy2Prof
                Assert-True ($reused.Id -eq 999999) "Start-Hy2Relay should reuse live process when config unchanged"
                Assert-Equal $hy2Ref.stops 0 "Start-Hy2Relay must not call Stop-Hy2Relay when config unchanged"

                # Start-Xray must expose -ForceHy2Restart and transport recovery callers must pass it
                $proberSrc = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\lib\prober.ps1"), [System.Text.Encoding]::UTF8)
                $ctrlSrc = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\lib\control-api.ps1"), [System.Text.Encoding]::UTF8)
                $runVpnSrc = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\run-vpn.ps1"), [System.Text.Encoding]::UTF8)
                Assert-True ($proberSrc -match 'function Start-Xray\(\[bool\]\$vpnOn,\s*\[switch\]\$ForceHy2Restart\)') "Start-Xray must accept -ForceHy2Restart switch"
                Assert-True ($proberSrc.Contains("Start-Hy2Relay `$curProf -ForceRestart:`$ForceHy2Restart")) "Start-Xray must forward -ForceHy2Restart to Start-Hy2Relay"
                Assert-True (([regex]::Matches($proberSrc, 'Start-Xray \$true -ForceHy2Restart')).Count -ge 3) "prober.ps1 must pass -ForceHy2Restart in health-fail, wake, and net-change recovery"
                Assert-True ($ctrlSrc -match '"POST /vpn/reconnect"[\s\S]{0,900}Start-Xray \$true -ForceHy2Restart') "POST /vpn/reconnect must pass -ForceHy2Restart"
                Assert-True (([regex]::Matches($runVpnSrc, 'Start-Xray \$true -ForceHy2Restart')).Count -ge 2) "run-vpn.ps1 watchdog xray recovery must pass -ForceHy2Restart"
                $hooksSrc = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\lib\hooks-tun.ps1"), [System.Text.Encoding]::UTF8)
                Assert-True ($hooksSrc -match 'AutoFix detected missing proxy listener[\s\S]{0,300}Start-Xray \$true -ForceHy2Restart') "Invoke-AppAutoFix missing listener recovery must pass -ForceHy2Restart"
                Assert-True ($proberSrc -match 'function Stop-UnityMeshProcesses[\s\S]{0,1200}\$script:hy2ActiveConfigJson\s*=\s*""') "Stop-UnityMeshProcesses must reset hy2ActiveConfigJson"
            } finally {
                $script:hy2Proc = $origHy2Proc
                $script:hy2ActiveConfigJson = $origHy2CfgJson
            }

            # 7. Full VPN toggle must call Apply-AllEnabledProxyHooks so Chrome policy suspends/restores
            $origFullTog = [bool]$script:state.full_vpn
            try {
                $hookRef = @{ calls = 0 }
                function Apply-AllEnabledProxyHooks { $hookRef.calls++ }
                function Hot-UpdateXrayRouting { return $true }
                Invoke-ControlRoute $null "POST" "/config/full_vpn/on" ""
                Assert-Equal ([bool]$script:state.full_vpn) $true "full_vpn should be true after /config/full_vpn/on"
                Assert-Equal $hookRef.calls 1 "full_vpn/on must refresh browser hooks"
                Invoke-ControlRoute $null "POST" "/config/full_vpn/off" ""
                Assert-Equal ([bool]$script:state.full_vpn) $false "full_vpn should be false after /config/full_vpn/off"
                Assert-Equal $hookRef.calls 2 "full_vpn/off must refresh browser hooks"
            } finally {
                $script:state.full_vpn = $origFullTog
            }
        } finally {
            $script:state.apps = $origApps
            $script:state.ignored_exes = $origIgnored
            $script:vpnEnabled = $origVpnEnabled
            $script:vpnStarting = $origVpnStarting
        }
    }

    Invoke-TestCase "T13_PAC_Shortcuts_FullVpnHooks_And_BrowserSyncHardening" {
        $origApps = @($script:state.apps)
        $origIgnored = @($script:state.ignored_exes)
        $origFull = [bool]$script:state.full_vpn
        $origVpnEnabled = $script:vpnEnabled
        $origVpnStarting = $script:vpnStarting
        try {
            # 1. Real Windows .lnk test: Update-BrowserShortcuts must NOT truncate at 1023 chars, must stay idempotent, and must clean legacy/truncated flags
            $lnkRoot = Join-Path $script:testTempRoot "lnk_test"
            $operaDir = Join-Path $lnkRoot "Programs\Opera"
            $scDir = Join-Path $lnkRoot "Shortcuts"
            New-Item -ItemType Directory -Force -Path $operaDir, $scDir | Out-Null
            $fakeOperaExe = Join-Path $operaDir "opera.exe"
            [System.IO.File]::WriteAllBytes($fakeOperaExe, [System.Text.Encoding]::ASCII.GetBytes("MZ_OPERA"))
            $lnkPath = Join-Path $scDir "Opera.lnk"
            $wsh = New-Object -ComObject WScript.Shell
            $sc0 = $wsh.CreateShortcut($lnkPath)
            $sc0.TargetPath = $fakeOperaExe
            $sc0.Arguments = "--user-flag=1"
            $sc0.Save()

            function Get-ShortcutDirs { return @($scDir) }
            Update-BrowserShortcuts $fakeOperaExe 10821 $true
            $sc1 = $wsh.CreateShortcut($lnkPath)
            $args1 = [string]$sc1.Arguments
            Assert-True ($args1.Length -lt 512) "Shortcut arguments too long (risk of 1023-char Windows .lnk truncation): len=$($args1.Length)"
            Assert-True ($args1.Contains('--proxy-pac-url="http://127.0.0.1:10810/pac/10821.pac"')) "Shortcut missing PAC URL flag: $args1"
            Assert-True ($args1.Contains("--force-webrtc-ip-handling-policy=disable_non_proxied_udp")) "Shortcut missing WebRTC flag (truncated?): $args1"
            Assert-True ($args1.Contains("--user-flag=1")) "Shortcut lost existing user argument: $args1"

            # Disable must restore cleanly, including repairing previously truncated --proxy-bypass-list without closing quote
            $scTrunc = $wsh.CreateShortcut($lnkPath)
            $scTrunc.Arguments = '--user-flag=1 --proxy-server="socks5://127.0.0.1:10821" --proxy-bypass-list="localhost;gemini.google.com;*.gemini'
            $scTrunc.Save()
            Update-BrowserShortcuts $fakeOperaExe 0 $false
            $sc2 = $wsh.CreateShortcut($lnkPath)
            Assert-Equal ([string]$sc2.Arguments) "--user-flag=1" "Update-BrowserShortcuts disable failed to clean truncated bypass flag: $($sc2.Arguments)"

            # 2. Loopback HTTP PAC server check (read-only /pac/<port>.pac without token, rejecting invalid ports)
            $pacHttpPort = ([UnityMeshFastProber]::FindFreeLoopbackPorts(1, 18940, 18990))[0]
            [UnityMeshControlHttpServer]::UpdatePacBypassDomains([string[]]$script:aiBypassDomains)
            [UnityMeshControlHttpServer]::Start($pacHttpPort, "pac_secret_token")
            try {
                $t1 = New-Object System.Net.Sockets.TcpClient("127.0.0.1", $pacHttpPort)
                $s1 = $t1.GetStream()
                $b1 = [System.Text.Encoding]::ASCII.GetBytes("GET /pac/10821.pac HTTP/1.1`r`nHost: 127.0.0.1`r`n`r`n")
                $s1.Write($b1, 0, $b1.Length); $s1.Flush()
                $r1 = (New-Object System.IO.StreamReader($s1, $utf8NoBom)).ReadToEnd()
                $t1.Close()
                Assert-True ($r1.Contains("200 OK") -and $r1.Contains("application/x-ns-proxy-autoconfig")) "PAC endpoint header mismatch: $r1"
                Assert-True ($r1.Contains("SOCKS5 127.0.0.1:10821") -and $r1.Contains("gemini.google.com") -and $r1.Contains("chatgpt.com") -and $r1.Contains("claude.ai") -and $r1.Contains("labs.google")) "PAC body missing expected routing: $r1"
                Assert-True (-not $r1.Contains("dnsResolve")) "PAC script must NOT call dnsResolve (would leak DNS)"

                # Execute the served PAC JS in Microsoft.JScript to verify actual runtime routing (AI, non-AI, LAN, 127.65.71.x, private IPv6, and public IPv6)
                $pacSplitIdx = $r1.IndexOf("`r`n`r`n")
                Assert-True ($pacSplitIdx -gt 0) "PAC HTTP response missing header/body delimiter"
                $pacJsBody = $r1.Substring($pacSplitIdx + 4)
                Add-Type -AssemblyName Microsoft.JScript
                $jsEng = [Microsoft.JScript.Vsa.VsaEngine]::CreateEngine()
                $pacCases = @(
                    @{ h = "gemini.google.com"; exp = "DIRECT" },
                    @{ h = "sub.gemini.google.com"; exp = "DIRECT" },
                    @{ h = "chatgpt.com"; exp = "DIRECT" },
                    @{ h = "api.openai.com"; exp = "DIRECT" },
                    @{ h = "claude.ai"; exp = "DIRECT" },
                    @{ h = "notebooklm.google.com"; exp = "DIRECT" },
                    @{ h = "labs.google"; exp = "DIRECT" },
                    @{ h = "aisandbox-pa.googleapis.com"; exp = "DIRECT" },
                    @{ h = "localhost"; exp = "DIRECT" },
                    @{ h = "intranet"; exp = "DIRECT" },
                    @{ h = "127.65.71.1"; exp = "DIRECT" },
                    @{ h = "192.168.1.10"; exp = "DIRECT" },
                    @{ h = "::1"; exp = "DIRECT" },
                    @{ h = "[::1]"; exp = "DIRECT" },
                    @{ h = "fe80::1"; exp = "DIRECT" },
                    @{ h = "fd00::1234"; exp = "DIRECT" },
                    @{ h = "evilchatgpt.com"; exp = "SOCKS5 127.0.0.1:10821" },
                    @{ h = "youtube.com"; exp = "SOCKS5 127.0.0.1:10821" },
                    @{ h = "www.google.com"; exp = "SOCKS5 127.0.0.1:10821" },
                    @{ h = "googleapis.com"; exp = "SOCKS5 127.0.0.1:10821" },
                    @{ h = "2606:4700:4700::1111"; exp = "SOCKS5 127.0.0.1:10821" },
                    @{ h = "[2606:4700:4700::1111]"; exp = "SOCKS5 127.0.0.1:10821" }
                )
                foreach ($pc in $pacCases) {
                    $evalSrc = $pacJsBody + "`nFindProxyForURL('https://' + '" + $pc.h + "' + '/', '" + $pc.h + "');"
                    $gotPac = [string][Microsoft.JScript.Eval]::JScriptEvaluate($evalSrc, $jsEng)
                    Assert-Equal $gotPac $pc.exp ("PAC FindProxyForURL mismatch for host=" + $pc.h)
                }

                # Out-of-range PAC port must still be forbidden without token
                $t2 = New-Object System.Net.Sockets.TcpClient("127.0.0.1", $pacHttpPort)
                $s2 = $t2.GetStream()
                $b2 = [System.Text.Encoding]::ASCII.GetBytes("GET /pac/80.pac HTTP/1.1`r`nHost: 127.0.0.1`r`n`r`n")
                $s2.Write($b2, 0, $b2.Length); $s2.Flush()
                $r2 = (New-Object System.IO.StreamReader($s2, $utf8NoBom)).ReadToEnd()
                $t2.Close()
                Assert-True ($r2.Contains("403 Forbidden")) "Out-of-range PAC port must return 403 without token: $r2"
            } finally {
                [UnityMeshControlHttpServer]::Stop()
            }

            # 3. Full VPN must suspend Gecko & chromium_lnk browser hooks too (not only chromium_policy)
            $hookTrace = [ordered]@{ geckoEnable = $null; lnkEnable = $null }
            function Update-GeckoProfiles([string]$geckoRel, [int]$port, [bool]$enable, [bool]$isZenBuiltin, [switch]$ResetToSystem) { $hookTrace.geckoEnable = $enable }
            function Update-BrowserShortcuts([string]$exePath, [int]$port, [bool]$enable) { $hookTrace.lnkEnable = $enable }
            $script:state.full_vpn = $true
            Apply-BrowserAutoConfig ([ordered]@{ id = "browser-zen"; exe = "C:\Program Files\Zen Browser\zen.exe"; mode = "gecko"; port = 10808; enabled = $true })
            Apply-BrowserAutoConfig ([ordered]@{ id = "browser-opera"; exe = $fakeOperaExe; mode = "chromium_lnk"; port = 10821; enabled = $true })
            Assert-Equal $hookTrace.geckoEnable $false "Full VPN must suspend Gecko user.js proxy hook"
            Assert-Equal $hookTrace.lnkEnable $false "Full VPN must suspend chromium_lnk shortcut proxy hook"
            $script:state.full_vpn = $false
            Apply-BrowserAutoConfig ([ordered]@{ id = "browser-zen"; exe = "C:\Program Files\Zen Browser\zen.exe"; mode = "gecko"; port = 10808; enabled = $true })
            Apply-BrowserAutoConfig ([ordered]@{ id = "browser-opera"; exe = $fakeOperaExe; mode = "chromium_lnk"; port = 10821; enabled = $true })
            Assert-Equal $hookTrace.geckoEnable $true "Split-VPN must enable Gecko user.js proxy hook"
            Assert-Equal $hookTrace.lnkEnable $true "Split-VPN must enable chromium_lnk shortcut proxy hook"

            # 4. Sync-InstalledBrowsers: must NOT resurrect removed Chrome from alternate path, and MUST migrate legacy app-<ts> Chrome id to browser-chrome
            $fakeSyncRoot = Join-Path $script:testTempRoot "sync_test"
            $chA = Join-Path $fakeSyncRoot "PF\Google\Chrome\Application\chrome.exe"
            $chB = Join-Path $fakeSyncRoot "PF86\Google\Chrome\Application\chrome.exe"
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $chA), (Split-Path -Parent $chB) | Out-Null
            [System.IO.File]::WriteAllBytes($chA, [System.Text.Encoding]::ASCII.GetBytes("MZ"))
            [System.IO.File]::WriteAllBytes($chB, [System.Text.Encoding]::ASCII.GetBytes("MZ"))
            function Get-InstalledBuiltinApps([bool]$discFlag, $existingApps) { return @(New-DefaultApps $discFlag) }
            function Discover-InstalledBrowsers { return @((Resolve-BrowserSpec $chA "")) }
            function Sync-AppProxyShieldPorts { }
            function Apply-AllEnabledProxyHooks { }

            $script:state.apps = @(New-DefaultApps $true)
            $script:state.ignored_exes = @($chB.ToLowerInvariant())
            $resurrected = Sync-InstalledBrowsers
            $foundCh = @($script:state.apps | Where-Object { ([string]$_.exe) -like "*chrome.exe" })
            Assert-Equal $foundCh.Count 0 "Sync-InstalledBrowsers resurrected removed Chrome via alternate path"

            # Legacy app-<ts> Chrome entry migration
            $script:state.ignored_exes = @()
            $legacyChrome = [ordered]@{ id = "app-1797535410172"; name = "Google Chrome"; exe = $chA; mode = "chromium_policy"; port = 10820; http_port = 10920; enabled = $true; builtin = $false; domains = ""; extra_cidrs = "" }
            $script:state.apps = @(New-DefaultApps $true) + @($legacyChrome)
            $migrated = Sync-InstalledBrowsers
            Assert-True $migrated "Sync-InstalledBrowsers should report changed=true when migrating legacy app-<ts> browser ID"
            $migratedCh = @($script:state.apps | Where-Object { $_.exe -eq $chA })
            Assert-Equal $migratedCh.Count 1 "Expected single migrated Chrome entry"
            Assert-Equal $migratedCh[0].id "browser-chrome" "Legacy app-<ts> Chrome ID must migrate to canonical browser-chrome"

            # 5. Disabled chromium_policy browser AutoFix must NOT restart sing-box/NRPT, and duplicate POST /apps/add with live backend should use Hot-UpdateXrayRouting
            $script:vpnEnabled = $true
            $script:vpnStarting = $false
            $migCounters = [ordered]@{ xray = 0; hot = 0; singbox = 0; status = 0 }
            function Send-HttpResponse($client, [int]$statusCode, [string]$statusText, [string]$jsonBody) { $migCounters.status = $statusCode }
            function Start-Xray([bool]$vpnOn) { $migCounters.xray++; return $true }
            function Hot-UpdateXrayRouting { $migCounters.hot++; return $true }
            function Sync-SingBoxAndNrpt { $migCounters.singbox++ }
            function Apply-BrowserAutoConfig($app) { }
            function Sync-WebViewProxyPolicies { }
            function Flush-SystemDnsCache { }
            function Test-PortListening([int]$port) { return $true }

            $migratedCh[0].enabled = $false
            $null = Invoke-AppAutoFix $migratedCh[0]
            Assert-Equal ([bool]$migratedCh[0].enabled) $true "AutoFix should enable disabled browser"
            Assert-Equal $migCounters.singbox 0 "AutoFix enabling disabled chromium_policy browser must NOT restart sing-box/NRPT"

            $migCounters.xray = 0; $migCounters.hot = 0; $migCounters.singbox = 0
            $dupAdd = ('{{"name":"Google Chrome","exe":"{0}","mode":"chromium_policy","domains":""}}' -f (Escape-JsonAscii $chA))
            Invoke-ControlRoute $null "POST" "/apps/add" $dupAdd
            Assert-Equal $migCounters.status 200 "Duplicate Chrome add HTTP status"
            Assert-Equal $migCounters.hot 1 "Duplicate Chrome add with listening backend should hot-update Xray routing"
            Assert-Equal $migCounters.xray 0 "Duplicate Chrome add with listening backend must NOT hard-restart Xray"
            Assert-Equal $migCounters.singbox 0 "Duplicate Chrome add must NOT restart sing-box"

            # 6. Root Uninstall-UnityMeshVPN.bat must also clean Full-VPN WebRTC/DoH + PAC shortcuts
            $rootUninst = [System.IO.File]::ReadAllText((Join-Path $repoRoot "Uninstall-UnityMeshVPN.bat"), [System.Text.Encoding]::UTF8)
            Assert-True ($rootUninst.Contains("WebRtcLocalhostIpHandling") -and $rootUninst.Contains("--proxy-pac-url")) "Root Uninstall-UnityMeshVPN.bat missing Full-VPN WebRTC/DoH or PAC shortcut cleanup"

            # 7. GUI Session-1 AutoFix graceful close must ONLY target true browsers with verified on-disk exe paths (never mode='chromium' Electron apps or leaf-only paths), dead BuildChromiumProxyBypassArg must be removed, and AutoFix launch must use live FullVpn
            $guiExe13 = Join-Path $repoRoot "payload\UnityMeshVPN.exe"
            $asmGui13 = [System.Reflection.Assembly]::LoadFrom($guiExe13)
            $mwType13 = $asmGui13.GetType("UnityMeshVPNApp.MainWindow")
            $flags13 = [System.Reflection.BindingFlags]"Public,NonPublic,Static,Instance"
            $mShouldClose = $mwType13.GetMethod("ShouldGracefulCloseBeforeAutoFix", $flags13)
            Assert-True ($null -ne $mShouldClose) "Missing MainWindow.ShouldGracefulCloseBeforeAutoFix"
            foreach ($trueMode in @("chromium_policy", "gecko", "chromium_lnk")) {
                Assert-Equal ([bool]$mShouldClose.Invoke($null, @($trueMode))) $true "ShouldGracefulCloseBeforeAutoFix('$trueMode') must be true"
            }
            foreach ($falseMode in @("chromium", "proxy_env", "discord_tun", "serein_tun", "telegram_tun", "", $null)) {
                $invokeArgs = [object[]]@($falseMode)
                Assert-Equal ([bool]$mShouldClose.Invoke($null, $invokeArgs)) $false "ShouldGracefulCloseBeforeAutoFix('$falseMode') must be false"
            }
            $mShouldCloseTarget = $mwType13.GetMethod("ShouldGracefulCloseTarget", $flags13)
            Assert-True ($null -ne $mShouldCloseTarget) "Missing MainWindow.ShouldGracefulCloseTarget"
            $fakeOperaExeRaw = $fakeOperaExe.ToString()
            Assert-Equal ([bool]$mShouldCloseTarget.Invoke($null, [object[]]@("chromium_policy", $fakeOperaExeRaw))) $true "ShouldGracefulCloseTarget must return true for true browser with existing on-disk path"
            Assert-Equal ([bool]$mShouldCloseTarget.Invoke($null, [object[]]@("chromium_policy", "chrome.exe"))) $false "ShouldGracefulCloseTarget must return false for bare leaf path so daemon preserves resolvedExe"
            Assert-Equal ([bool]$mShouldCloseTarget.Invoke($null, [object[]]@("chromium", $fakeOperaExeRaw))) $false "ShouldGracefulCloseTarget must return false for mode=chromium Electron apps"
            $fixResType13 = $asmGui13.GetType("UnityMeshVPNApp.AppAutoFixResult")
            Assert-True ($null -ne $fixResType13.GetField("FullVpn")) "AppAutoFixResult must expose FullVpn field"
            Assert-True ($null -eq $mwType13.GetMethod("BuildChromiumProxyBypassArg", $flags13)) "Dead method BuildChromiumProxyBypassArg must be removed from MainWindow"
            $appsCs = [System.IO.File]::ReadAllText((Join-Path $repoRoot "payload\src\gui\MainWindow.Apps.cs"), [System.Text.Encoding]::UTF8)
            Assert-True ($appsCs.Contains("if (!ShouldGracefulCloseTarget(mode, exePath)) return;")) "TryGracefulCloseBrowserSession1 must gate on ShouldGracefulCloseTarget(mode, exePath)"
            Assert-True (-not $appsCs.Contains("bool diagFullVpn")) "DiagnoseApp must not capture stale pre-dialog diagFullVpn"
            Assert-True (-not $appsCs.Contains("BuildChromiumProxyBypassArg")) "Dead method BuildChromiumProxyBypassArg must not remain in MainWindow.Apps.cs"
        } finally {
            $script:state.apps = $origApps
            $script:state.ignored_exes = $origIgnored
            $script:state.full_vpn = $origFull
            $script:vpnEnabled = $origVpnEnabled
            $script:vpnStarting = $origVpnStarting
        }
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
