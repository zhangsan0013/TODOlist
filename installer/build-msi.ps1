param(
    [Parameter(Mandatory)][ValidateSet('x64', 'x86')][string]$Arch,
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Output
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

$work = [IO.Path]::GetFullPath("$PSScriptRoot\..\target\installer\$Arch")
New-Item -ItemType Directory -Force -Path "$work\Icon" | Out-Null
foreach ($path in "$work\TODOList.cab", "$work\TODOList.msi") {
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
}
Copy-Item -LiteralPath "$PSScriptRoot\..\assets\TODOList.ico" -Destination "$work\Icon\TODOList.ico" -Force
Copy-Item -LiteralPath $app.FullName -Destination "$work\TODOList.exe" -Force
& makecab.exe /D CompressionType=MSZIP "$work\TODOList.exe" "$work\TODOList.cab" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "makecab.exe 失败，退出码 $LASTEXITCODE。" }

# 两种架构共用安装位置和升级标识，组件标识按架构固定。
$upgradeCode = '{7E6FFD60-FC91-4C08-A650-FA33992780C3}'
$productCode = [guid]::NewGuid().ToString('B').ToUpperInvariant()
if ($Arch -eq 'x64') {
    $platform = 'x64'
    $component = '{D503708F-F39A-4B9A-8C21-8B7A5B9DD1A9}'
    $attributes = 260  # 64 位组件，注册表键路径
    $locator = 18      # 64 位注册表原始值
} else {
    $platform = 'Intel'
    $component = '{375A2BF3-0B00-4BD4-B33D-F9FEAA37A5D1}'
    $attributes = 4
    $locator = 2
}

$installer = New-Object -ComObject WindowsInstaller.Installer
$view = $stream = $summary = $null
$database = Invoke-MsiMethod $installer OpenDatabase "$work\TODOList.msi",3
try {
    $summary = $database.GetType().InvokeMember('SummaryInformation', 'GetProperty', $null, $database, @(10))
    $properties = @{
        1 = 936
        2 = 'Installation Database'
        3 = 'TODOList'
        4 = 'TODOList'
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

    $marker = "Software\TODOList\$upgradeCode"
    $run = 'Software\Microsoft\Windows\CurrentVersion\Run'
    $command = '"[AppFolder]TODOList.exe" --startup'
    Add-MsiTable Property 'Property|Value' 's72|l0' Property @(
        'ProductName|TODOList'
        'Manufacturer|TODOList'
        'ProductLanguage|2052'
        "ProductVersion|$Version"
        "ProductCode|$productCode"
        "UpgradeCode|$upgradeCode"
        'SecureCustomProperties|PREVIOUSPRODUCTS;NEWERPRODUCTS'
        'REINSTALLMODE|emus'  # 切换架构时也替换版本号相同的程序文件
        'LIMITUI|1'
        'ARPPRODUCTICON|TODOList.ico'
        'ARPNOMODIFY|1'
        "CommandKey|$marker"
    )
    Add-MsiTable Directory 'Directory|Directory_Parent|DefaultDir' 's72|S72|l255' Directory @(
        'TARGETDIR||SourceDir'
        'LocalAppDataFolder|TARGETDIR|.'
        'Programs|LocalAppDataFolder|Programs'
        'AppFolder|Programs|TODOList'
        'ProgramMenuFolder|TARGETDIR|.'
    )
    Add-MsiTable Component 'Component|ComponentId|Directory_|Attributes|Condition|KeyPath' 's72|S38|s72|i2|S255|S72' Component @(
        "App|$component|AppFolder|$attributes||Command"
    )
    Add-MsiTable Feature 'Feature|Feature_Parent|Title|Description|Display|Level|Directory_|Attributes' 's38|S38|L64|L255|I2|i2|S72|i2' Feature @(
        'Main||TODOList||1|1||0'
    )
    Add-MsiTable FeatureComponents 'Feature_|Component_' 's38|s72' 'Feature_|Component_' @('Main|App')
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
        'StartMenu|ProgramMenuFolder|TODOList|App|[#TODOList.exe]||||TODOList.ico|0|1|AppFolder'
    )

    # 同版本换架构和安装新版均先移除旧产品。禁止用旧包覆盖新版。
    Add-MsiTable Upgrade 'UpgradeCode|VersionMin|VersionMax|Language|Attributes|Remove|ActionProperty' 's38|S20|S20|S255|i4|S255|s72' 'UpgradeCode|VersionMin|VersionMax|Language|Attributes' @(
        "$upgradeCode||$Version||512||PREVIOUSPRODUCTS"
        "$upgradeCode|$Version|||2||NEWERPRODUCTS"
    )
    Add-MsiTable LaunchCondition 'Condition|Description' 's255|l255' Condition @(
        'Installed OR NOT NEWERPRODUCTS|已安装更新版本的 TODOList。'
    )

    # 安装时仅在 HKCU 私有键下登记命令。正常卸载且 Run 的命令仍指向本程序时，
    # 将该值的删除目标切到 Run。升级和便携版的启动项保持原样。
    Add-MsiTable Registry 'Registry|Root|Key|Name|Value|Component_' 's72|i2|l255|L255|L0|s72' Registry @(
        "Command|1|[CommandKey]|TODOList|$command|App"
        "Marker|1|$marker|-||App"
    )
    Add-MsiTable RegLocator 'Signature_|Root|Key|Name|Type' 's72|i2|s255|S255|I2' Signature_ @(
        "Startup|1|$run|TODOList|$locator"
    )
    # AppSearch 读取注册表原始值时仍查询 Signature，空表表示无需匹配文件。
    Add-MsiTable Signature 'Signature|FileName|MinVersion|MaxVersion|MinSize|MaxSize|MinDate|MaxDate|Languages' 's72|s255|S20|S20|I4|I4|I4|I4|S255' Signature @()
    Add-MsiTable AppSearch 'Property|Signature_' 's72|s72' 'Property|Signature_' @('STARTUPCOMMAND|Startup')
    Add-MsiTable CustomAction 'Action|Type|Source|Target' 's72|i2|S72|S255' Action @(
        "ExpectedCommand|51|ExpectedStartup|$command"
        "SelectRunKey|51|CommandKey|$run"
    )
    Add-MsiTable InstallExecuteSequence 'Action|Condition|Sequence' 's72|S255|I2' Action @(
        'FindRelatedProducts||25'
        'LaunchConditions||100'
        'AppSearch|Installed|400'
        'CostInitialize||800'
        'FileCost||900'
        'CostFinalize||1000'
        'InstallValidate||1400'
        'InstallInitialize||1500'
        'RemoveExistingProducts|PREVIOUSPRODUCTS|1510'
        'ProcessComponents||1600'
        'UnpublishFeatures||1800'
        'ExpectedCommand|REMOVE="ALL" AND NOT UPGRADINGPRODUCTCODE|2500'
        'SelectRunKey|ExpectedStartup AND STARTUPCOMMAND ~= ExpectedStartup|2510'
        'RemoveRegistryValues||2600'
        'RemoveShortcuts||3200'
        'RemoveFiles||3500'
        'RemoveFolders||3600'
        'InstallFiles||4000'
        'CreateShortcuts||4500'
        'WriteRegistryValues||5000'
        'RegisterUser||6000'
        'RegisterProduct||6100'
        'PublishFeatures||6300'
        'PublishProduct||6400'
        'InstallFinalize||6600'
    )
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
