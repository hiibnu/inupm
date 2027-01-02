//! What people asked each other to approve. Some of it is answered already.

use super::{ME, TODAY};
use crate::{
    Amount, Answer, ApprovalDraft, ApprovalKind, ApprovalProblem, ConversationId, LeaveType,
    MemberId, Moment, TaskId, Workspace,
};

const FINANCE: ConversationId = ConversationId(4);

fn draft(kind: ApprovalKind, title: &str, note: &str, approvers: &[u64]) -> ApprovalDraft {
    ApprovalDraft {
        kind,
        title: title.into(),
        note: note.into(),
        files: Vec::new(),
        approvers: approvers.iter().copied().map(MemberId).collect(),
        is_in_order: false,
        task: None,
        chat: None,
    }
}

fn rupiah(amount: i64) -> ApprovalKind {
    ApprovalKind::Purchase {
        amount: Amount::whole(amount),
    }
}

fn day(ago: u32, hour: u32, minute: u32) -> Moment {
    Moment::new(TODAY - ago, hour, minute)
}

fn yes(at: Moment, reason: &str) -> Answer {
    Answer {
        is_yes: true,
        reason: reason.into(),
        at,
    }
}

pub(super) fn set_approvals(workspace: &mut Workspace) -> Result<(), ApprovalProblem> {
    ask_me(workspace)?;
    ask_others(workspace)
}

fn ask_me(workspace: &mut Workspace) -> Result<(), ApprovalProblem> {
    let scanners = ApprovalDraft {
        is_in_order: true,
        task: Some(TaskId(205)),
        ..draft(
            rupiah(7_400_000),
            "Dua scanner cadangan untuk pintu 3",
            "Scanner lama sudah dua kali diservis bulan ini. Harga dari vendor yang sama dengan pembelian tahun lalu.",
            &[2, 1, 16],
        )
    };
    let agreed = yes(day(1, 15, 40), "Memang sudah perlu diganti.");
    workspace.note_approval((MemberId(6), day(1, 14, 10)), scanners, [agreed])?;

    let forklifts = ApprovalDraft {
        chat: Some((FINANCE, None)),
        ..draft(
            rupiah(18_500_000),
            "Perpanjang sewa tiga forklift sampai Juni",
            "Kontrak lama habis 31 Januari.",
            &[1, 16],
        )
    };
    workspace.note_approval((MemberId(5), day(0, 9, 5)), forklifts, [])?;

    let leave = ApprovalKind::Leave {
        from: TODAY + 10,
        to: TODAY + 12,
        leave: Some(LeaveType::Annual),
    };
    let leave = draft(
        leave,
        "Cuti menengok orang tua",
        "Naskah halaman layanan saya selesaikan sebelum berangkat.",
        &[1],
    );
    workspace.note_approval((MemberId(7), day(0, 8, 35)), leave, [])
}

fn ask_others(workspace: &mut Workspace) -> Result<(), ApprovalProblem> {
    let access = draft(
        ApprovalKind::Other,
        "Akses VPN untuk vendor printer label",
        "Dibutuhkan selama dua minggu untuk uji coba.",
        &[12],
    );
    let declined = Answer {
        is_yes: false,
        reason: "Vendor cukup memakai jaringan tamu. Saya bantu siapkan aksesnya.".into(),
        at: day(1, 11, 25),
    };
    workspace.note_approval((ME, day(2, 10, 0)), access, [declined])?;

    let leave = ApprovalKind::Leave {
        from: TODAY + 17,
        to: TODAY + 18,
        leave: Some(LeaveType::Annual),
    };
    let leave = draft(leave, "Cuti acara keluarga", "", &[9, 16]);
    let answers = [
        yes(day(3, 9, 15), "Sisa cuti Anda masih cukup."),
        yes(day(2, 17, 30), ""),
    ];
    workspace.note_approval((ME, day(4, 13, 0)), leave, answers)?;

    let plan = ApprovalDraft {
        is_in_order: true,
        task: Some(TaskId(207)),
        ..draft(
            ApprovalKind::Document,
            "Rencana kembali ke versi lama, versi 3",
            "Mohon dibaca bagian 2, di situ ada perubahan setelah rapat Senin.",
            &[4, 16],
        )
    };
    let checked = yes(day(0, 9, 30), "Langkahnya sudah saya coba di staging.");
    workspace.note_approval((ME, day(1, 16, 45)), plan, [checked])
}
