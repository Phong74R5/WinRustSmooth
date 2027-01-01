#Requires -RunAsAdministrator
<#
.SYNOPSIS
  Imports (or removes with -Undo) the WinRustSmooth self-signed code-signing certificate
  into LocalMachine\Root and LocalMachine\TrustedPublisher so Windows trusts all signed
  .exe and .msi binaries transparently on this PC.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\Trust-CodeSigningCert.ps1
  powershell -ExecutionPolicy Bypass -File .\Trust-CodeSigningCert.ps1 -Undo
#>
param(
    [string]$CertPath = (Join-Path $PSScriptRoot "WinRustSmooth-CodeSigning.cer"),
    [switch]$Undo
)

$ErrorActionPreference = 'Stop'

if (!(Test-Path -LiteralPath $CertPath)) {
    throw "Certificate file not found: $CertPath"
}

$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($CertPath)
$thumb = $cert.Thumbprint
Write-Host "Certificate: $($cert.Subject)"
Write-Host "Thumbprint : $thumb"
Write-Host "Valid Until: $($cert.NotAfter)"

if ($Undo) {
    foreach ($store in @("Cert:\LocalMachine\Root", "Cert:\LocalMachine\TrustedPublisher")) {
        $existing = Join-Path $store $thumb
        if (Test-Path $existing) {
            Remove-Item -LiteralPath $existing -Force
            Write-Host "Removed from $store"
        }
    }
    Write-Host "Done: certificate trust removed."
    exit 0
}

Import-Certificate -FilePath $CertPath -CertStoreLocation "Cert:\LocalMachine\Root" | Out-Null
Import-Certificate -FilePath $CertPath -CertStoreLocation "Cert:\LocalMachine\TrustedPublisher" | Out-Null
Write-Host "Trusted in LocalMachine\Root and LocalMachine\TrustedPublisher."
Write-Host "All WinRustSmooth .exe and .msi files are now verified as Trusted Publishers on this machine."

# SIG # Begin signature block
# MIIHRQYJKoZIhvcNAQcCoIIHNjCCBzICAQExDzANBglghkgBZQMEAgEFADB5Bgor
# BgEEAYI3AgEEoGswaTA0BgorBgEEAYI3AgEeMCYCAwEAAAQQH8w7YFlLCE63JNLG
# KX7zUQIBAAIBAAIBAAIBAAIBADAxMA0GCWCGSAFlAwQCAQUABCAYaY1Rsa3gIyyg
# ImssWnAEWTJeODFStvDq4vxL4Xaq0qCCBCowggQmMIICjqADAgECAhB+dK4Gp/CY
# iku2ijD7JL6RMA0GCSqGSIb3DQEBCwUAMCsxKTAnBgNVBAMMIFdpblJ1c3RTbW9v
# dGggTG9jYWwgQ29kZSBTaWduaW5nMB4XDTI3MDEwMTEzMzQ1NFoXDTMyMDEwMTEz
# NDQ1M1owKzEpMCcGA1UEAwwgV2luUnVzdFNtb290aCBMb2NhbCBDb2RlIFNpZ25p
# bmcwggGiMA0GCSqGSIb3DQEBAQUAA4IBjwAwggGKAoIBgQDmzh7M+4tB9k/CCJq9
# x2Rx261hc2nDlK4MvjUfrvKQgzINYDzmBfY2qC1doElzGwofmBkjyF4Tl+v9YSmX
# Jze/Cu3Hn1Ol/81DwloiV609ztkv0KhzWVUctDJfCHdzVe7MUk0fq7+SsV3l8QuQ
# PTRdOW4M4YF2KoPm4bsRsE/bDPSWdCsYmkT8Fj7WXqFAiszvwDVE2qa6KaYoQMxB
# HG2RNrkHxbsd1WxwJ0L8025wO3oU9pqWt2bAEZpAWYZAsZd4GU6reZlsAVvwVt2I
# P2oGd+43BttCz9tSKPEL/aAuH9g3Q0mdVI+Y4mjzdoDiv8WEUd9n5ASzIlIkfaH+
# ChWb6xL5uzjzoVIwlN4i9I7YOiLH5umNvy+8KStm0fAAyHuOJ3VZrbpWEfX39+6Q
# Pwd9rkOrMWgjU1W+w3Ggp5BhV2TEa5A2Toq3JGphTzICgjtAdHdsVXWPCfvDqn5P
# lBLt+noUKoitO7pLKQt5b8aQJYUNSLMGxiZabVpI9m1grJUCAwEAAaNGMEQwDgYD
# VR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMDMB0GA1UdDgQWBBT8+uVN
# LK51VRHTPHaLEGcelDB8IDANBgkqhkiG9w0BAQsFAAOCAYEAjbzgnPNbiF6KqZbO
# +IFYpJN6VFq+NqBlSeEyAPciXVqmy5tXkcSHxS23MqflnP4jbgOBg9KY2RzvPyon
# 1TdKrdDKNsT7EuTbUWMr4gZrJc9kmmlVN1x7phYiIiMmH7QNnC8dM4CXNy7kKHc8
# PyTK4qQEnuxKBna6icjkWKgrizdqQ2Rmol0wKx8zc/oOLEPrZ4DlRFnt2+VtxWwk
# FUz8vP2o5jetg2MADN5K184iRSaLFzA+HF9y7d0xMse1NEoETKSjJuvPzMNcCTAw
# 7ltsvLc+9u9Hh/ab8GM/8iVQbRAIY5V9iMHI4iOSVD9QjQhUhagSk1dHqaff4vP/
# GTGf57g7UEUOuQT7yMcZoR5AwNjcjqzBAqG3K9XSTkFwLzt2BPmImrIb7X1okwOO
# vIkOYuavkGEbE5i02jBbccSWxVq85lHxA48fPNRt/RzAtQB+FtZ5AN0wJhg2Nuu2
# j6fdzUn8GZ4MQq0JVkpSfLBZihOOlFB3UhaKXH4Qz+zZwUVzMYICcTCCAm0CAQEw
# PzArMSkwJwYDVQQDDCBXaW5SdXN0U21vb3RoIExvY2FsIENvZGUgU2lnbmluZwIQ
# fnSuBqfwmIpLtoow+yS+kTANBglghkgBZQMEAgEFAKCBhDAYBgorBgEEAYI3AgEM
# MQowCKACgAChAoAAMBkGCSqGSIb3DQEJAzEMBgorBgEEAYI3AgEEMBwGCisGAQQB
# gjcCAQsxDjAMBgorBgEEAYI3AgEVMC8GCSqGSIb3DQEJBDEiBCDnLipfvK3WznOs
# hXjgPHfAJXSZgBw5jgBdxI3DOCmtiDANBgkqhkiG9w0BAQEFAASCAYCP5Kc/O5N7
# P5lDRMWwmn8WMRM24qh00j7tvoRrVq9fU6c9oRppRWlu95w/v/ef8WfU7iMUi2Av
# P7v45/xfmuPAv7x9IlZ881OvfpvUFAxfYUvmoXCDwP5aMcBPbnxpKfTvi+kX6Fou
# bO0x5+5sbvw5XHfneM7KWu3t3dTCGNstSRVfomHQQvkA428SgF94Or2KQaE6Ndhc
# 3lP4/3tsLlrnp+b7WBE1kwqc0+Hxu/r3RjSphaC3oy2YgfTs4+wl9jeza9fCKn4x
# o6pthE+b5cht4ex7qrb37OuxCmt31JV7nL+3BcgS21se2IAy6v8Z1LrVaTx2FH/A
# dTDOgso0bLaOwGQIPoV4qre+EqJmYefKxsKxlJbRTrO3y4BJRL0AlLyq59gVUeHI
# G6q3nqPpcgkcf2eIL7TwtwZTRItHZpIWU4iAtdm+EXoJlKuBpmsh43whskevbXdd
# YFemgTv7tFzDVMfNoILmJ3vRiVl2FzuTcK6mIYIytLA83L9Z24LcbHA=
# SIG # End signature block
