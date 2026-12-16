use super::*;

const TEXT: i32 = 410;
const DATE: i32 = 411;
const TIME: i32 = 412;
const TIMED: i32 = 413;
const CLEAR: i32 = 414;
const TIP: i32 = 415;
const FORMAT: &str = "可手动输入 YYYY-MM-DD 或 YYYY-MM-DD HH:MM";

pub(super) struct Deadline {
    ui: Dialog,
    pub value: Option<Due>,
    syncing: bool,
    created: Option<String>,
}

impl Deadline {
    pub(super) fn new(ui: Dialog, value: Option<Due>, created: Option<String>) -> Self {
        Self {
            ui,
            value,
            syncing: false,
            created,
        }
    }

    unsafe fn setup(&mut self, hwnd: HWND) -> Result<(), String> {
        let ui = &mut self.ui;
        ui.setup(hwnd, "截止时间", 420, 218);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_DATE_CLASSES,
        };
        if InitCommonControlsEx(&controls) == 0 {
            return Err("无法初始化系统日期控件".into());
        }
        ui.control("STATIC", "输入或选择截止时间", 0, 0, [20, 16, 176, 22])?;
        if let Some(created) = &self.created {
            ui.control(
                "STATIC",
                &format!("创建于 {created}"),
                0,
                0,
                [200, 16, 210, 22],
            )?;
        }
        let text = ui.control(
            "EDIT",
            "",
            TEXT,
            WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            [20, 43, 380, 29],
        )?;
        SendMessageW(text, EM_SETLIMITTEXT, 48, 0);
        let date = ui.control("SysDateTimePick32", "", DATE, WS_TABSTOP, [20, 88, 153, 29])?;
        SendMessageW(
            date,
            DTM_SETFORMATW,
            0,
            wide("yyyy-MM-dd").as_ptr() as isize,
        );
        ui.control(
            "BUTTON",
            "指定时间",
            TIMED,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            [190, 89, 95, 28],
        )?;
        let time = ui.control(
            "SysDateTimePick32",
            "",
            TIME,
            WS_TABSTOP | DTS_TIMEFORMAT,
            [295, 88, 105, 29],
        )?;
        SendMessageW(time, DTM_SETFORMATW, 0, wide("HH:mm").as_ptr() as isize);
        ui.control("STATIC", FORMAT, TIP, 0, [20, 128, 385, 36])?;
        ui.button("清除截止时间", CLEAR, [20, 170, 121, 32])?;
        ui.button("取消", IDCANCEL, [226, 170, 80, 32])?;
        ui.button("确定", IDOK, [316, 170, 84, 32])?;
        let value = self.value.map(Due::local).unwrap_or_default();
        SetWindowTextW(text, wide(&value).as_ptr());
        self.update_pickers();
        SetFocus(text);
        SendMessageW(text, EM_SETSEL, 0, -1);
        Ok(())
    }

    unsafe fn update_pickers(&mut self) {
        let hwnd = self.ui.hwnd;
        let text = window_text(GetDlgItem(hwnd, TEXT));
        let text = text.trim();
        let mut t = SYSTEMTIME::default();
        let timed = if text.is_empty() {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
            false
        } else {
            let Ok((input, timed)) = crate::time::parse_parts(text) else {
                return;
            };
            t = input;
            timed
        };
        self.syncing = true;
        SendDlgItemMessageW(hwnd, DATE, DTM_SETSYSTEMTIME, 0, &t as *const _ as isize);
        if timed {
            SendDlgItemMessageW(hwnd, TIME, DTM_SETSYSTEMTIME, 0, &t as *const _ as isize);
        }
        CheckDlgButton(hwnd, TIMED, u32::from(timed));
        EnableWindow(GetDlgItem(hwnd, TIME), i32::from(timed));
        SetDlgItemTextW(hwnd, TIP, wide(FORMAT).as_ptr());
        self.syncing = false;
    }

    unsafe fn update_text(&mut self) {
        let hwnd = self.ui.hwnd;
        let mut t = SYSTEMTIME::default();
        let mut time = SYSTEMTIME::default();
        let timed = IsDlgButtonChecked(hwnd, TIMED) == BST_CHECKED;
        self.syncing = true;
        EnableWindow(GetDlgItem(hwnd, TIME), i32::from(timed));
        SendDlgItemMessageW(hwnd, DATE, DTM_GETSYSTEMTIME, 0, &mut t as *mut _ as isize);
        if timed {
            SendDlgItemMessageW(
                hwnd,
                TIME,
                DTM_GETSYSTEMTIME,
                0,
                &mut time as *mut _ as isize,
            );
            t.wHour = time.wHour;
            t.wMinute = time.wMinute;
        }
        SetDlgItemTextW(hwnd, TEXT, wide(&crate::time::stamp(t, timed)).as_ptr());
        SetDlgItemTextW(hwnd, TIP, wide(FORMAT).as_ptr());
        self.syncing = false;
    }
}

pub(super) unsafe extern "system" fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        let dialog = &mut *(lp as *mut Deadline);
        if let Err(e) = dialog.setup(hwnd) {
            message_box(hwnd, &e, APP_NAME, MB_OK | MB_ICONERROR);
            EndDialog(hwnd, IDCANCEL as isize);
        } else {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp as _);
        }
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Deadline;
    if ptr.is_null() {
        return 0;
    }
    if matches!(msg, WM_CTLCOLOREDIT | WM_CTLCOLORDLG | WM_CTLCOLORSTATIC) {
        return (*ptr).ui.color(wp as HDC);
    }
    if msg == WM_DRAWITEM {
        return (*ptr).ui.draw_button(&*(lp as *const DRAWITEMSTRUCT));
    }
    if (*ptr).syncing {
        return 0;
    }
    match msg {
        WM_COMMAND => match (wp & 0xffff) as i32 {
            IDOK => {
                let text = window_text(GetDlgItem(hwnd, TEXT));
                // 回拨时钟后同一当地钟点可能出现两次。未修改的值保留原 UTC 时刻。
                if (*ptr).value.is_some_and(|due| due.local() == text) {
                    EndDialog(hwnd, IDOK as isize);
                    return 1;
                }
                match Due::parse(&text) {
                    Ok(value) => {
                        (*ptr).value = value;
                        EndDialog(hwnd, IDOK as isize);
                    }
                    Err(e) => {
                        SetDlgItemTextW(hwnd, TIP, wide(&e).as_ptr());
                        SetFocus(GetDlgItem(hwnd, TEXT));
                    }
                }
            }
            IDCANCEL => {
                EndDialog(hwnd, IDCANCEL as isize);
            }
            CLEAR => {
                (*ptr).value = None;
                EndDialog(hwnd, IDOK as isize);
            }
            TIMED if wp >> 16 == BN_CLICKED as usize => (*ptr).update_text(),
            TEXT if wp >> 16 == EN_CHANGE as usize => (*ptr).update_pickers(),
            _ => return 0,
        },
        WM_NOTIFY
            if matches!(
                (*(lp as *const NMHDR)).code,
                DTN_DATETIMECHANGE | DTN_CLOSEUP
            ) =>
        {
            (*ptr).update_text()
        }
        _ => return 0,
    }
    1
}
