//! The goals of the sample company, with what people said about them.

use super::{ME, TODAY};
use crate::{
    Amount, GoalPlan, GoalProblem, GoalStatus, KeyResult, Measure, MemberId, Moment, ProjectId,
    Quarter, ResultId, Workspace,
};

/// Title, start, target, and unit. Without numbers the linked tasks count.
type Row = (&'static str, Option<(i64, i64, &'static str)>);
/// Days ago, who, how it goes, the note, and the results that moved.
type News = (u32, u64, GoalStatus, &'static str, &'static [(usize, i64)]);

struct Sample {
    title: &'static str,
    owner: MemberId,
    project: Option<ProjectId>,
    results: &'static [Row],
    news: &'static [News],
}

const NOW: [Sample; 4] = [
    Sample {
        title: "Semua gudang bekerja lewat Portal gudang",
        owner: MemberId(2),
        project: Some(ProjectId(1)),
        results: &[
            ("Gudang yang memakai portal", Some((1, 6, "gudang"))),
            ("Waktu penerimaan per truk", Some((45, 25, "menit"))),
            ("Tugas peluncuran selesai", None),
        ],
        news: &[
            (
                7,
                2,
                GoalStatus::OnTrack,
                "Surabaya mulai memakai portal minggu ini.",
                &[(0, 2)],
            ),
            (
                1,
                2,
                GoalStatus::AtRisk,
                "Integrasi printer label masih menunggu vendor. Kalau belum selesai minggu depan, Cikarang mundur satu minggu.",
                &[(1, 41)],
            ),
        ],
    },
    Sample {
        title: "Pelanggan menemukan jawabannya sendiri di situs baru",
        owner: MemberId(15),
        project: Some(ProjectId(2)),
        results: &[
            ("Halaman yang sudah tayang", Some((0, 12, "halaman"))),
            (
                "Pertanyaan berulang ke tim dukungan",
                Some((120, 60, "per minggu")),
            ),
        ],
        news: &[(
            2,
            15,
            GoalStatus::OnTrack,
            "Halaman layanan sudah tayang, pertanyaan soal ongkir mulai turun.",
            &[(0, 5), (1, 104)],
        )],
    },
    Sample {
        title: "Audit tahunan selesai tanpa temuan besar",
        owner: MemberId(5),
        project: Some(ProjectId(3)),
        results: &[
            (
                "Dokumen yang sudah ditandatangani",
                Some((0, 18, "dokumen")),
            ),
            ("Tugas audit selesai", None),
        ],
        news: &[(
            3,
            5,
            GoalStatus::Behind,
            "Tiga vendor belum mengirim faktur Desember.",
            &[(0, 4)],
        )],
    },
    Sample {
        title: "Tim produk merilis perubahan kecil lebih sering",
        owner: ME,
        project: None,
        results: &[("Rilis per bulan", Some((1, 4, "rilis")))],
        news: &[],
    },
];

const BEFORE: [Sample; 1] = [Sample {
    title: "Stok ketiga gudang terlihat dari satu tempat",
    owner: MemberId(12),
    project: None,
    results: &[
        ("Gudang dengan data stok harian", Some((0, 3, "gudang"))),
        ("Selisih stok saat opname", Some((8, 2, "%"))),
    ],
    news: &[(
        9,
        12,
        GoalStatus::OnTrack,
        "Opname terakhir selisihnya 3%. Sisanya ikut target gudang triwulan ini.",
        &[(0, 3), (1, 3)],
    )],
}];

pub(super) fn set_goals(workspace: &mut Workspace) -> Result<(), GoalProblem> {
    let quarter = Quarter::of(workspace.now());
    let samples = NOW.iter().map(|sample| (quarter, sample));
    let before = BEFORE.iter().map(|sample| (quarter.previous(), sample));
    for (quarter, sample) in samples.chain(before) {
        add(workspace, quarter, sample)?;
    }
    Ok(())
}

fn add(workspace: &mut Workspace, quarter: Quarter, sample: &Sample) -> Result<(), GoalProblem> {
    let results = sample.results.iter().map(|(title, numbers)| KeyResult {
        id: ResultId::NEW,
        title: (*title).into(),
        measure: numbers.map_or(Measure::Tasks, |(from, to, unit)| Measure::Number {
            from: Amount::whole(from),
            to: Amount::whole(to),
            unit: unit.into(),
        }),
    });
    let plan = GoalPlan {
        title: sample.title.into(),
        owner: sample.owner,
        quarter,
        results: results.collect(),
        projects: sample.project.into_iter().collect(),
        tasks: Vec::new(),
    };
    let (id, _) = workspace.save_goal(None, plan)?;
    let results = workspace.goal(id).map(|goal| goal.plan.results.clone());
    let results = results.unwrap_or_default();
    for (ago, by, status, note, values) in sample.news {
        let values = values.iter().filter_map(|(ix, value)| {
            let result = results.get(*ix)?;
            Some((result.id, Amount::whole(*value)))
        });
        let values: Vec<_> = values.collect();
        let at = Moment::new(TODAY - ago, 16, 20);
        workspace.check_in_by(id, (MemberId(*by), at), *status, note, &values);
    }
    Ok(())
}
