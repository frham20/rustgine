# Gets the two signed DLLs of AMD's FidelityFX SDK that the upscaling loads, into
# .tooling/fsr, from where the build copies them beside the program. They are AMD's,
# under the license of the SDK (Kits/FidelityFX/docs/license.md in its repository), and are
# not part of this one. Run it once, then build.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$tag = 'v2.4.0'
$source = "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/$tag/Kits/FidelityFX/signedbin"
$folder = Join-Path (Split-Path $PSScriptRoot) '.tooling\fsr'
$downloads = Join-Path $folder 'download'
New-Item -ItemType Directory -Force $downloads | Out-Null

# The files of that tag, by their SHA-256.
$files = [ordered]@{
    'amd_fidelityfx_loader_dx12.dll' = 'e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb'
    'amd_fidelityfx_upscaler_dx12.dll' = 'aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace'
}
foreach ($name in $files.Keys) {
    Write-Host "Downloading $name ($tag)..."
    $file = Join-Path $downloads $name
    Invoke-WebRequest "$source/$name" -OutFile $file -UseBasicParsing
    $signature = Get-AuthenticodeSignature -LiteralPath $file
    $hash = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    if ($hash -ne $files[$name] -or $signature.Status -ne 'Valid' -or
        $signature.SignerCertificate.Subject -notmatch 'O="?Advanced Micro Devices') {
        Remove-Item -LiteralPath $file
        throw "$name is not the expected file signed by AMD ($($signature.Status)): it was not kept."
    }
    Move-Item -LiteralPath $file -Destination (Join-Path $folder $name) -Force
}
Remove-Item -LiteralPath $downloads
Write-Host "Done: build again, then choose an upscaling in Settings > Rendering."
