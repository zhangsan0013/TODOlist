param(
    [Parameter(Mandatory)][ValidateSet('x64', 'x86')][string]$Arch,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Output,
    [string]$ResourceCompiler,
    [guid]$LabId
)

$ErrorActionPreference = 'Stop'
$app = Get-Item -LiteralPath $Exe
if ($app.VersionInfo.ProductVersion -ne $Version) {
    throw "程序资源版本 $($app.VersionInfo.ProductVersion) 与 Cargo 版本 $Version 不一致。"
}

# Windows Installer 的自动化接口通过 IDispatch 提供方法。
function Invoke-MsiMethod($Object, $Method, [object[]]$Arguments) {
    $Object.GetType().InvokeMember($Method, 'InvokeMethod', $null, $Object, $Arguments)
}

# Windows Installer 表归档依次包含列名、列类型、表名及主键、数据行。
function Add-MsiTable($Name, $Columns, $Types, $Keys, [string[]]$Rows) {
    $lines = @($Columns, $Types, "$Name|$Keys") + $Rows
    $file = "$Name.idt"
    [IO.File]::WriteAllLines("$work\$file", ($lines -replace '\|', "`t"), [Text.Encoding]::GetEncoding(936))
    Invoke-MsiMethod $database Import $work,$file
}

$root = [IO.Path]::GetFullPath("$PSScriptRoot\..")
$work = "$root\target\installer\$Arch"
$upgradeCode = '{7E6FFD60-FC91-4C08-A650-FA33992780C3}'
$productName = 'TODOList'
$registry = 'Software\TODOList'
$run = 'Software\Microsoft\Windows\CurrentVersion\Run'
$defaultFolder = '[LocalAppDataFolder]Programs\TODOList'
$legacyBase = '[LocalAppDataFolder]'
if ($PSBoundParameters.ContainsKey('LabId')) {
    if ($LabId -eq [guid]::Empty -or $LabId -eq [guid]$upgradeCode) { throw '无效的隔离测试 ID。' }
    $lab = "$root\target\installer-lab\$LabId"
    $work = "$lab\build\$Arch"
    $upgradeCode = $LabId.ToString('B').ToUpperInvariant()
    $productName = "TODOListLab-$LabId"
    $registry = "Software\$productName"
    $run = "$registry\Run"
    $defaultFolder = "$lab\默认 安装"
    $legacyBase = "$lab\旧版 数据"
}
$productCode = [guid]::NewGuid().ToString('B').ToUpperInvariant()
# 组件的文件位置可随大版本升级而变化，不能复用旧产品的组件标识。
$component = [guid]::NewGuid().ToString('B').ToUpperInvariant()
if ($Arch -eq 'x64') {
    $target = 'x86_64-pc-windows-msvc'
    $platform = 'x64'
    $attributes = 260  # 64 位组件，注册表键路径
    $locator = 18      # 64 位注册表原始值
} else {
    $target = 'i686-pc-windows-msvc'
    $platform = 'Intel'
    $attributes = 4
    $locator = 2
}

New-Item -ItemType Directory -Force -Path "$work\Icon", "$work\Binary" | Out-Null
if (-not $ResourceCompiler) {
    $kits = Get-ItemPropertyValue 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' KitsRoot10
    $ResourceCompiler = Get-ChildItem (Join-Path $kits 'bin\*\x86\rc.exe') |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}
& $ResourceCompiler /nologo /fo "$work\folders.res" "$PSScriptRoot\folders.rc"
if ($LASTEXITCODE -ne 0) { throw "安装向导资源编译失败，退出码 $LASTEXITCODE。" }
$build = "$root\target\installer\actions"
& cargo rustc --locked --offline --release --manifest-path "$PSScriptRoot\Cargo.toml" --target-dir $build --target $target -- -C "link-arg=$work\folders.res"
if ($LASTEXITCODE -ne 0) { throw "安装向导编译失败，退出码 $LASTEXITCODE。" }
Copy-Item -LiteralPath "$build\$target\release\folders.dll" -Destination "$work\Binary\Folders.dll" -Force
foreach ($path in "$work\TODOList.cab", "$work\TODOList.msi") {
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
}
Copy-Item -LiteralPath "$root\assets\TODOList.ico" -Destination "$work\Icon\TODOList.ico" -Force
Copy-Item -LiteralPath $app.FullName -Destination "$work\TODOList.exe" -Force
& makecab.exe /D CompressionType=MSZIP "$work\TODOList.exe" "$work\TODOList.cab" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "makecab.exe 失败，退出码 $LASTEXITCODE。" }

$installer = New-Object -ComObject WindowsInstaller.Installer
$view = $stream = $summary = $null
$database = Invoke-MsiMethod $installer OpenDatabase "$work\TODOList.msi",3
try {
    $summary = $database.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $database, @(10))
    $properties = @{
        1 = 936
        2 = 'Installation Database'
        3 = $productName
        4 = $productName
        7 = "$platform;2052"
        9 = [guid]::NewGuid().ToString('B').ToUpperInvariant()
        14 = 500
        15 = 10  # 内嵌 CAB，当前用户安装，无需提升权限
        19 = 2
    }
    foreach ($id in $properties.Keys) {
        $summary.GetType().InvokeMember('Property', 'SetProperty', $null, $summary, @($id, $properties[$id]))
    }
    Invoke-MsiMethod $summary Persist
    [IO.File]::WriteAllText("$work\_ForceCodepage.idt", "`r`n`r`n936`t_ForceCodepage`r`n", [Text.Encoding]::ASCII)
    Invoke-MsiMethod $database Import $work,'_ForceCodepage.idt'
    Invoke-MsiMethod $database Import $PSScriptRoot,'_Validation.idt'

    $marker = "$registry\$upgradeCode"
    $storage = "$registry\Storage"
    $command = '"[INSTALLDIR]TODOList.exe" --startup'
    Add-MsiTable Property 'Property|Value' 's72|l0' Property @(
        "ProductName|$productName"
        "Manufacturer|$productName"
        'ProductLanguage|2052'
        "ProductVersion|$Version"
        "ProductCode|$productCode"
        "UpgradeCode|$upgradeCode"
        'SecureCustomProperties|PREVIOUSPRODUCTS;NEWERPRODUCTS;INSTALLDIR;PREVIOUSFOLDER;PREVIOUSCOMMAND;STARTUPCOMMAND'
        'REINSTALLMODE|emus'
        'ARPPRODUCTICON|TODOList.ico'
        'ARPNOMODIFY|1'
        "StorageKey|$storage"
        "StartupKey|$marker\Startup"
        "ProgramBytes|$($app.Length)"
    )
    Add-MsiTable Directory 'Directory|Directory_Parent|DefaultDir' 's72|S72|l255' Directory @(
        'TARGETDIR||SourceDir'
        'LocalAppDataFolder|TARGETDIR|.'
        'Programs|LocalAppDataFolder|Programs'
        "INSTALLDIR|Programs|$productName"
        "DataDirectory|TARGETDIR|$productName"
        'ProgramMenuFolder|TARGETDIR|.'
    )
    # 数据目录和定位值随安装写入，不登记为卸载资源。
    Add-MsiTable Component 'Component|ComponentId|Directory_|Attributes|Condition|KeyPath' 's72|S38|s72|i2|S255|S72' Component @(
        "App|$component|INSTALLDIR|$attributes||Command"
        'Data||DataDirectory|4||DataPath'
    )
    Add-MsiTable CreateFolder 'Directory_|Component_' 's72|s72' 'Directory_|Component_' @('DataDirectory|Data')
    Add-MsiTable IniFile 'IniFile|FileName|DirProperty|Section|Key|Value|Action|Component_' 's72|l255|S72|l96|l128|l0|i2|s72' IniFile @(
        "Installed|TODOList.install|INSTALLDIR|TODOList|StorageKey|$storage|0|App"
    )
    Add-MsiTable Binary 'Name|Data' 's72|v0' Name @('Folders|Folders.dll')
    Add-MsiTable Feature 'Feature|Feature_Parent|Title|Description|Display|Level|Directory_|Attributes' 's38|S38|L64|L255|I2|i2|S72|i2' Feature @(
        'Main||TODOList||1|1||0'
    )
    Add-MsiTable FeatureComponents 'Feature_|Component_' 's38|s72' 'Feature_|Component_' @('Main|App', 'Main|Data')
    $fileVersion = Invoke-MsiMethod $installer FileVersion $app.FullName,$false
    Add-MsiTable File 'File|Component_|FileName|FileSize|Version|Language|Attributes|Sequence' 's72|s72|l255|i4|S72|S20|I2|i2' File @(
        "TODOList.exe|App|TODOList.exe|$($app.Length)|$fileVersion|2052|512|1"
    )
    Add-MsiTable Media 'DiskId|LastSequence|DiskPrompt|Cabinet|VolumeLabel|Source' 'i2|i4|L64|S255|S32|S72' DiskId @('1|1||#TODOList.cab||')
    # CAB 必须直接写入 MSI 存储流，普通表导入会为流名加上表名前缀。
    $stream = Invoke-MsiMethod $installer CreateRecord 1
    Invoke-MsiMethod $stream SetStream 1,"$work\TODOList.cab"
    $view = Invoke-MsiMethod $database OpenView 'INSERT INTO `_Streams` (`Name`, `Data`) VALUES (''TODOList.cab'', ?)'
    Invoke-MsiMethod $view Execute $stream
    Invoke-MsiMethod $view Close
    Add-MsiTable Icon 'Name|Data' 's72|v0' Name @('TODOList.ico|TODOList.ico')
    Add-MsiTable Shortcut 'Shortcut|Directory_|Name|Component_|Target|Arguments|Description|Hotkey|Icon_|IconIndex|ShowCmd|WkDir' 's72|s72|l128|s72|s72|S255|L255|I2|S72|I2|I2|S72' Shortcut @(
        "StartMenu|ProgramMenuFolder|$productName|App|[#TODOList.exe]||||TODOList.ico|0|1|INSTALLDIR"
    )

    # 同版本换架构和安装新版均先移除旧产品。禁止用旧包覆盖新版。
    Add-MsiTable Upgrade 'UpgradeCode|VersionMin|VersionMax|Language|Attributes|Remove|ActionProperty' 's38|S20|S20|S255|i4|S255|s72' 'UpgradeCode|VersionMin|VersionMax|Language|Attributes' @(
        "$upgradeCode||$Version||512||PREVIOUSPRODUCTS"
        "$upgradeCode|$Version|||2||NEWERPRODUCTS"
    )
    Add-MsiTable LaunchCondition 'Condition|Description' 's255|l255' Condition @(
        'Installed OR NOT NEWERPRODUCTS|已安装更新版本的 TODOList。'
    )

    # 仅当 Run 仍指向旧安装时更新。其余情况把写入目标留在本产品私有键下。
    Add-MsiTable Registry 'Registry|Root|Key|Name|Value|Component_' 's72|i2|l255|L255|L0|s72' Registry @(
        "Command|1|$marker|TODOList|$command|App"
        "Location|1|$marker|InstallFolder|[INSTALLDIR]|App"
        "Startup|1|[StartupKey]|TODOList|$command|App"
        "Marker|1|$marker|-||App"
        "DataPath|1|$storage|DataDirectory|[DataPathValue]|Data"
    )
    Add-MsiTable RegLocator 'Signature_|Root|Key|Name|Type' 's72|i2|s255|S255|I2' Signature_ @(
        "Startup|1|$run|TODOList|$locator"
        "Command|1|$marker|TODOList|$locator"
        "Folder|1|$marker|InstallFolder|$locator"
    )
    Add-MsiTable Signature 'Signature|FileName|MinVersion|MaxVersion|MinSize|MaxSize|MinDate|MaxDate|Languages' 's72|s255|S20|S20|I4|I4|I4|I4|S255' Signature @()
    Add-MsiTable AppSearch 'Property|Signature_' 's72|s72' 'Property|Signature_' @(
        'STARTUPCOMMAND|Startup'
        'PREVIOUSCOMMAND|Command'
        'PREVIOUSFOLDER|Folder'
    )
    Add-MsiTable CustomAction 'Action|Type|Source|Target' 's72|i2|S72|S255' Action @(
        "DefaultProgram|51|DefaultFolder|$defaultFolder"
        "LegacyLocation|51|LegacyBase|$legacyBase"
        'ChooseFolders|1|Folders|ChooseFolders'
        'PrepareFolders|1|Folders|PrepareFolders'
        "SelectRunKey|51|StartupKey|$run"
    )
    $prepare = @(
        'FindRelatedProducts||25'
        'LaunchConditions||100'
        'AppSearch||400'
        'DefaultProgram||410'
        'LegacyLocation||420'
    )
    Add-MsiTable InstallUISequence 'Action|Condition|Sequence' 's72|S255|I2' Action ($prepare + @(
        'ChooseFolders|NOT Installed AND UILevel = 5|430'
        'ExecuteAction||1300'
    ))
    Add-MsiTable InstallExecuteSequence 'Action|Condition|Sequence' 's72|S255|I2' Action ($prepare + @(
        'PrepareFolders||430'
        'CostInitialize||800'
        'FileCost||900'
        'CostFinalize||1000'
        'InstallValidate||1400'
        'InstallInitialize||1500'
        'RemoveExistingProducts|PREVIOUSPRODUCTS|1510'
        'ProcessComponents||1600'
        'UnpublishFeatures||1800'
        'SelectRunKey|PREVIOUSCOMMAND AND STARTUPCOMMAND ~= PREVIOUSCOMMAND AND (PREVIOUSPRODUCTS OR (REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE))|2500'
        'RemoveRegistryValues||2600'
        'RemoveIniValues||3100'
        'RemoveShortcuts||3200'
        'RemoveFiles||3500'
        'RemoveFolders||3600'
        'CreateFolders||3700'
        'InstallFiles||4000'
        'CreateShortcuts||4500'
        'WriteRegistryValues||5000'
        'WriteIniValues||5100'
        'RegisterUser||6000'
        'RegisterProduct||6100'
        'PublishFeatures||6300'
        'PublishProduct||6400'
        'InstallFinalize||6600'
    ))
    Add-MsiTable AdminExecuteSequence 'Action|Condition|Sequence' 's72|S255|I2' Action @(
        'CostInitialize||800'
        'FileCost||900'
        'CostFinalize||1000'
        'InstallValidate||1400'
        'InstallInitialize||1500'
        'InstallAdminPackage||3900'
        'InstallFiles||4000'
        'InstallFinalize||6600'
    )
    Invoke-MsiMethod $database Commit
} finally {
    foreach ($object in $view, $stream, $summary, $database) {
        if ($object) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($object) }
    }
}
Copy-Item -LiteralPath "$work\TODOList.msi" -Destination "$Output\TODOList-$Arch.msi" -Force
