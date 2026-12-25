//! Demo: archivos temporales, volcados y cachés. Las fechas cuentan desde hoy, porque la edad
//! de lo que se limpia se calcula contra el día en que se mira.

use super::*;

fn ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * 86_400)
}

pub(super) fn add(c: &Ctx) {
    let d = &c.d;

    // Temporales de Ana: de varias edades. Lo de hoy no sale; el .docx sale aparte.
    let tmp = &d.temp;
    c.bulk(&format!(r"{tmp}\Setup-8F3A21"), &[("setup.exe", 6), ("data1.cab", 60), ("data2.cab", 34)], 300 * MB, ago(41));
    c.bulk(&format!(r"{tmp}\nsu8E1C.tmp"), &[("unpack\\app.7z", 9), ("unpack\\readme.txt", 1)], 210 * MB, ago(20));
    c.bulk(&format!(r"{tmp}\vscode-inno-updater-1712"), &[("CodeSetup.exe", 1)], 95 * MB, ago(15));
    c.file(&format!(r"{tmp}\AdobeARM.log"), 3 * MB, ago(60));
    c.file(&format!(r"{tmp}\tmp4a7b.tmp"), 18 * MB, ago(12));
    c.file(&format!(r"{tmp}\descarga-de-hoy.tmp"), 30 * MB, ago(0));
    // Carpeta vieja con un archivo de hace dos días dentro: se mira lo más nuevo.
    c.file(&format!(r"{tmp}\build-cache\obj\a.o"), 140 * MB, ago(2));
    c.fs.add_dir(&format!(r"{tmp}\build-cache"), ago(50));
    c.file(&format!(r"{tmp}\Presupuesto reforma.docx"), 85 * KB, ago(30));

    // Temporales de Windows.
    let wt = format!(r"{}\Temp", d.windows);
    c.bulk(&format!(r"{wt}\Setup-9C2D"), &[("install.cab", 9), ("install.log", 1)], 300 * MB, ago(25));
    c.file(&format!(r"{wt}\MpCmdRun.log"), 2 * MB, ago(18));
    c.file(&format!(r"{wt}\msedge_installer.log"), 700 * KB, ago(33));

    // Un volcado del navegador y uno de pantalla azul.
    c.file(&format!(r"{}\CrashDumps\chrome.exe.7312.dmp", d.local_app_data), 240 * MB, ago(12));
    c.file(&format!(r"{}\Minidump\102524-9812-01.dmp", d.windows), 2 * MB, ago(40));

    // El instalador del controlador de la gráfica, ya usado.
    c.bulk(
        &format!(r"{}NVIDIA\DisplayDriver\560.94\Win11_Win10_64Bit_International_DCH", d.system_drive),
        &[("setup.exe", 1), ("Display.Driver\\nv_disp.cab", 40), ("Display.Driver\\nvlddmkm.sys", 20)],
        520 * MB,
        ago(95),
    );

    // Caché de Chrome (el perfil y los marcadores no se tocan) y de Discord (abierto en la demo).
    let chrome = format!(r"{}\Google\Chrome\User Data", d.local_app_data);
    c.bulk(&format!(r"{chrome}\Default\Cache\Cache_Data"), &[("data_1", 1), ("data_2", 3), ("f_000a1c", 4)], 250 * MB, ago(1));
    c.bulk(&format!(r"{chrome}\Default\Code Cache\js"), &[("index", 1), ("0f2a_0", 20)], 60 * MB, ago(1));
    c.file(&format!(r"{chrome}\Default\GPUCache\data_1"), 8 * MB, ago(1));
    c.file(&format!(r"{chrome}\ShaderCache\GPUCache\data_1"), 15 * MB, ago(3));
    c.file(&format!(r"{chrome}\Default\Bookmarks"), 120 * KB, ago(2));
    c.file(&format!(r"{chrome}\Default\Login Data"), 60 * KB, ago(2));
    c.file(&format!(r"{chrome}\Default\Service Worker\CacheStorage\a"), 90 * MB, ago(5));
    let discord = format!(r"{}\discord", d.app_data);
    c.bulk(&format!(r"{discord}\Code Cache\js"), &[("index", 1), ("1c9b_0", 9)], 50 * MB, ago(3));
    c.file(&format!(r"{discord}\GPUCache\data_1"), 12 * MB, ago(3));

    // Sombreadores compilados.
    c.bulk(&format!(r"{}\D3DSCache\3f8a91c0b2", d.local_app_data), &[("d3d_a.bin", 3), ("d3d_b.bin", 4)], 140 * MB, ago(9));
    c.bulk(&format!(r"{}\NVIDIA\DXCache", d.local_app_data), &[("a1b2c3.toc", 1), ("a1b2c3.bin", 30)], 60 * MB, ago(9));
}
