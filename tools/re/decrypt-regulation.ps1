param([string]$In, [string]$Out)
$hex = "99 BF FC 36 6A 6B C8 C6 F5 82 7D 09 36 02 D6 76 C4 28 92 A0 1C 20 7F B0 24 D3 AF 4E 49 3F EF 99"
$key = [byte[]]($hex.Split(' ') | ForEach-Object { [Convert]::ToByte($_, 16) })
$data = [IO.File]::ReadAllBytes($In)
$aes = [Security.Cryptography.Aes]::Create()
$aes.Mode = 'CBC'; $aes.Padding = 'None'; $aes.Key = $key
$aes.IV = $data[0..15]
$dec = $aes.CreateDecryptor().TransformFinalBlock($data, 16, (($data.Length - 16) - (($data.Length - 16) % 16)))
[IO.File]::WriteAllBytes($Out, $dec)
[Text.Encoding]::ASCII.GetString($dec, 0, 4)
[Text.Encoding]::ASCII.GetString($dec, 0x28, 4)
