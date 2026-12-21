# Copies sherpa-onnx / ONNX Runtime DLLs next to cargo test binaries
# (tests run from target/debug/deps, which is not where the build script puts them).
$profile = Join-Path (Split-Path $PSScriptRoot -Parent) 'src-tauri\target\debug'
$deps = Join-Path $profile 'deps'
if (-not (Test-Path $deps)) { exit 0 }
foreach ($name in @('onnxruntime.dll','onnxruntime_providers_shared.dll','sherpa-onnx-c-api.dll','sherpa-onnx-cxx-api.dll','DirectML.dll')) {
  $src = Join-Path $profile $name
  $dst = Join-Path $deps $name
  if ((Test-Path $src) -and (-not (Test-Path $dst))) { Copy-Item $src $dst -Force }
}
exit 0
