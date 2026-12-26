//! Soltar un programa o un acceso directo encima de la ventana.
//!
//! Raíz tiene permiso de administrador y el Explorador no, y Windows no deja que uno le arrastre
//! nada al otro con el sistema de ahora (OLE), que es el que pone `winit`. El de antes,
//! `WM_DROPFILES`, sí llega si la ventana dice que lo quiere.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Ole::RevokeDragDrop;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{CallWindowProcW, ChangeWindowMessageFilterEx, GWLP_WNDPROC, GetWindowLongPtrW, MSGFLT_ALLOW, SetWindowLongPtrW, WM_DROPFILES, WNDPROC};

#[cfg(not(test))]
use crate::instance::dropped;
#[cfg(test)]
use tests::dropped;

/// Con él pasa Windows la lista de archivos de un programa a otro. No sale en su documentación.
const WM_COPYGLOBALDATA: u32 = 0x0049;

/// El procedimiento que tenía la ventana.
static BEFORE: AtomicIsize = AtomicIsize::new(0);

/// Acepta lo que se suelte en la ventana. Se llama desde su hilo; a partir de la segunda vez no
/// hace nada.
pub fn accept(hwnd: isize) {
    if BEFORE.load(Ordering::Relaxed) != 0 {
        return;
    }
    let h = hwnd as HWND;
    // SAFETY: es nuestra ventana, sigue viva y este es su hilo. `on_message` vive tanto como el
    // programa y le pasa lo que no es suyo al procedimiento que había.
    unsafe {
        let before = GetWindowLongPtrW(h, GWLP_WNDPROC);
        if before == 0 {
            return;
        }
        BEFORE.store(before, Ordering::Relaxed);
        SetWindowLongPtrW(h, GWLP_WNDPROC, on_message as *const () as isize);
        // Mientras haya uno de los de ahora, Windows no usa el de antes.
        RevokeDragDrop(h);
        for msg in [WM_DROPFILES, WM_COPYGLOBALDATA] {
            ChangeWindowMessageFilterEx(h, msg, MSGFLT_ALLOW, null_mut());
        }
        DragAcceptFiles(h, 1);
    }
}

unsafe extern "system" fn on_message(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_DROPFILES {
        let files = w as HDROP;
        // SAFETY: la lista llega con el mensaje y es de quien lo recibe, que la suelta una vez.
        let path = unsafe {
            let path = first(files);
            DragFinish(files);
            path
        };
        dropped(path);
        return 0;
    }
    // SAFETY: `BEFORE` es lo que dio Windows para llamar al procedimiento que tenía esta ventana.
    unsafe { CallWindowProcW(std::mem::transmute::<*const (), WNDPROC>(BEFORE.load(Ordering::Relaxed) as *const ()), h, msg, w, l) }
}

/// La primera ruta de la lista.
///
/// # Safety
/// `files` tiene que ser una lista de `WM_DROPFILES` que nadie haya soltado aún.
unsafe fn first(files: HDROP) -> Option<String> {
    // SAFETY: sin búfer solo dice cuántas letras hacen falta; después escribe como mucho las que caben.
    let path = unsafe {
        let n = DragQueryFileW(files, 0, null_mut(), 0) as usize;
        let mut buf = vec![0u16; n + 1];
        let n = DragQueryFileW(files, 0, buf.as_mut_ptr(), buf.len() as u32) as usize;
        buf.truncate(n);
        String::from_utf16_lossy(&buf)
    };
    Some(path).filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DROPFILES;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindowTextLengthW, HWND_MESSAGE, SendMessageW};

    use super::*;

    thread_local! {
        static SEEN: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
    }

    pub fn dropped(path: Option<String>) {
        SEEN.with_borrow_mut(|s| s.push(path));
    }

    /// Una lista como la que hace el Explorador.
    fn list(paths: &[&str]) -> HDROP {
        let text: Vec<u16> = paths.iter().flat_map(|p| p.encode_utf16().chain(Some(0))).chain(Some(0)).collect();
        let head = size_of::<DROPFILES>();
        // SAFETY: el bloque mide lo que se escribe en él.
        unsafe {
            let block = GlobalAlloc(GMEM_MOVEABLE, head + text.len() * 2);
            let at = GlobalLock(block).cast::<u8>();
            at.cast::<DROPFILES>().write_unaligned(DROPFILES { pFiles: head as u32, pt: std::mem::zeroed(), fNC: 0, fWide: 1 });
            std::ptr::copy_nonoverlapping(text.as_ptr().cast::<u8>(), at.add(head), text.len() * 2);
            GlobalUnlock(block);
            block as HDROP
        }
    }

    #[test]
    fn lo_que_se_suelta_llega_y_la_ventana_sigue_funcionando() {
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        // SAFETY: una ventana de prueba, invisible y de este hilo; las listas las suelta quien las recibe.
        unsafe {
            let h = CreateWindowExW(0, wide("STATIC").as_ptr(), wide("Raíz").as_ptr(), 0, 0, 0, 10, 10, HWND_MESSAGE, null_mut(), null_mut(), std::ptr::null());
            assert!(!h.is_null());
            accept(h as isize);
            accept(h as isize);
            let exe = r"C:\Program Files\Ñandú 测试 🎮\a b.exe";
            assert_eq!(SendMessageW(h, WM_DROPFILES, list(&[exe, r"C:\otro.exe"]) as WPARAM, 0), 0);
            assert_eq!(SendMessageW(h, WM_DROPFILES, list(&[]) as WPARAM, 0), 0);
            assert_eq!(SEEN.take(), [Some(exe.to_string()), None]);
            // Lo demás lo sigue atendiendo el procedimiento de siempre.
            assert_eq!(GetWindowTextLengthW(h), 4);
            DestroyWindow(h);
        }
    }
}
