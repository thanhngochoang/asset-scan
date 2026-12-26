use std::fs;
use std::path::Path;

use assetscan_core::config::Config;
use assetscan_core::import::{self, Category};
use assetscan_core::model::{
    ChangeFlag, Hardware, Inventory, Patch, Registration, Software, Timestamp,
};
use assetscan_core::publish::{Report, publish};

const HW: &str = include_str!("fixtures/PC-001_DESKTOP-TEST_HW_20220913164611.csv");
const SW: &str = include_str!("fixtures/PC-001_DESKTOP-TEST_SW_20220913164611.csv");

fn software(key: &str, name: &str, vendor: &str, version: &str) -> Software {
    Software {
        name: name.into(),
        vendor: vendor.into(),
        version: version.into(),
        scope: "64bit/HKLM".into(),
        registry_key: key.into(),
        change: ChangeFlag::None,
    }
}

fn patch(name: &str, parent: &str) -> Patch {
    Patch {
        name: name.into(),
        parent: parent.into(),
        ..Patch::default()
    }
}

/// Deliberately unsorted: publishing has to sort.
fn inventory(second: u8) -> Inventory {
    let mut registration = Registration {
        hardware_no: "PC-001".into(),
        ..Registration::default()
    };
    registration.inputs[0] = "12".into();
    Inventory {
        registration,
        hardware: Hardware {
            manufacturer: "Dell Inc.".into(),
            model: "OptiPlex 7040".into(),
            serial: "TEST123".into(),
            computer_name: "DESKTOP-TEST".into(),
            cpu: "Intel(R) Core(TM) i5-6500 CPU @ 3.20GHz".into(),
            cpu_count: "1".into(),
            core_count: "4".into(),
            logical_processor_count: "4".into(),
            cpu_clock_mhz: "3192".into(),
            memory_bytes: "12763410432".into(),
            ip_address: "192.0.2.116".into(),
            mac_address: "00005E005301".into(),
            os_name: "Windows 10 Pro (64bit)".into(),
            user_name: "tester".into(),
            ..Hardware::default()
        },
        hardware_change: ChangeFlag::None,
        software: vec![
            software("git", "Git", "The Git Development Community", "2.35.1.2"),
            software(
                "dbf",
                "dbForge Studio 2020 for MySQL, v9.0.338",
                "Devart",
                "9.0.338",
            ),
            software("7z", "7-Zip 21.07 (x64)", "Igor Pavlov", "21.07"),
        ],
        patches: vec![
            patch("KB5005699", "Microsoft Windows"),
            patch("KB5003791", "Microsoft Windows"),
        ],
        collected_at: Timestamp {
            year: 2022,
            month: 9,
            day: 13,
            hour: 16,
            minute: 46,
            second,
        },
    }
}

/// The layout for existing importers.
fn csv_config() -> Config {
    Config::parse(b"[output]\nformat=csv\nheaders=japanese").unwrap()
}

fn run(inventory: Inventory, data: &Path, share: &Path) -> Report {
    publish(inventory, &csv_config(), data, share).unwrap()
}

/// Name and change flag of every row of the delivered software file.
fn flags(share: &Path, second: u8) -> Vec<(String, String)> {
    let path = share.join(format!("DESKTOP-TEST_SW_202209131646{second:02}.csv"));
    let text = fs::read_to_string(path).unwrap();
    csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(text.trim_start_matches('\u{feff}').as_bytes())
        .records()
        .map(|record| record.unwrap())
        .map(|record| (record[6].to_owned(), record[12].to_owned()))
        .filter(|(_, flag)| !flag.is_empty())
        .collect()
}

#[test]
fn csv_files_have_the_documented_layout() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let report = run(inventory(11), data.path(), share.path());

    let names: Vec<_> = report
        .delivered
        .iter()
        .map(|path| path.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "DESKTOP-TEST_HW_20220913164611.csv",
            "DESKTOP-TEST_SW_20220913164611.csv",
        ]
    );
    assert_eq!(fs::read_to_string(&report.delivered[0]).unwrap(), HW);
    assert_eq!(fs::read_to_string(&report.delivered[1]).unwrap(), SW);
    assert_eq!(fs::read_dir(share.path()).unwrap().count(), 2);
}

#[test]
fn later_runs_flag_changes_but_not_removals() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    run(inventory(1), data.path(), share.path());
    assert!(flags(share.path(), 1).is_empty());

    let mut next = inventory(2);
    next.software.retain(|item| item.registry_key != "git");
    next.software[0].name = "dbForge Studio 2022".into();
    next.software[1].version = "22.00".into();
    next.software
        .push(software("npp", "Notepad++", "Notepad++ Team", "8"));
    next.patches.push(patch("KB5016616", "Microsoft Windows"));
    next.hardware.ip_address = "192.0.2.9".into();
    run(next, data.path(), share.path());

    let flag = |name: &str, flag: &str| (name.to_owned(), flag.to_owned());
    assert_eq!(
        flags(share.path(), 2),
        [
            flag("dbForge Studio 2022", "UPDATE"),
            flag("Notepad++", "ADD"),
            flag("KB5016616", "ADD"),
        ]
    );
    let hardware = share.path().join("DESKTOP-TEST_HW_20220913164602.csv");
    assert!(
        fs::read_to_string(hardware)
            .unwrap()
            .ends_with("\"UPDATE\",\r\n")
    );
}

#[test]
fn an_unreachable_share_loses_nothing() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    run(inventory(1), data.path(), share.path());

    let mut changed = inventory(2);
    changed.software.push(software("npp", "Notepad++", "", ""));
    let offline = run(changed.clone(), data.path(), &share.path().join("missing"));
    assert!(offline.delivery_error.is_some());
    assert_eq!((offline.delivered.len(), offline.waiting.len()), (0, 2));

    changed.collected_at.second = 3;
    let online = run(changed, data.path(), share.path());
    assert_eq!((online.delivered.len(), online.waiting.len()), (4, 0));
    assert_eq!(flags(share.path(), 2), [("Notepad++".into(), "ADD".into())]);
    assert!(flags(share.path(), 3).is_empty());
}

#[test]
fn waiting_files_are_never_overwritten() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    run(inventory(1), data.path(), &share.path().join("missing"));
    let again = publish(inventory(1), &csv_config(), data.path(), share.path());
    assert!(again.is_err());
    let next = run(inventory(2), data.path(), share.path());
    assert_eq!(next.delivered.len(), 4);
}

#[test]
fn a_damaged_state_does_not_stop_the_run() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    fs::write(data.path().join("state.json"), "{").unwrap();
    let report = run(inventory(1), data.path(), share.path());
    assert!(report.ignored_state.is_some());
    assert_eq!(report.delivered.len(), 2);
    assert!(
        run(inventory(2), data.path(), share.path())
            .ignored_state
            .is_none()
    );
}

#[test]
fn unusual_registration_values_stay_inside_the_folder() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut odd = inventory(1);
    odd.registration.hardware_no = r"..\..\x/y".into();
    odd.registration.inputs[1] = "say \"hi\"\r\nbye".into();
    let report = run(odd, data.path(), share.path());
    assert_eq!(report.delivered[0].parent(), Some(share.path()));
    let text = fs::read_to_string(&report.delivered[0]).unwrap();
    assert!(text.contains("\"say \"\"hi\"\"  bye\""));
    assert_eq!(text.lines().count(), 2);

    let mut missing = inventory(2);
    missing.registration.hardware_no.clear();
    let report = run(missing, data.path(), share.path());
    let name = report.delivered[0].file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("DESKTOP-TEST_HW_"));
}

#[test]
fn headers_and_fields_follow_the_settings() {
    let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let ini = b"[form]\nlabel1=Department\ninput2=[invalid]\n[output]\nformat=csv";
    let config = Config::parse(ini).unwrap();
    let report = publish(inventory(1), &config, data.path(), share.path()).unwrap();
    let text = fs::read_to_string(&report.delivered[0]).unwrap();
    let start = "\u{feff}\"Management number\",\"Inventory tool ID\",\"Department\",\"Input 3\",";
    assert!(text.starts_with(start), "{text}");
}

#[test]
fn delivered_files_can_be_read_back() {
    for ini in [
        "[output]\nformat=csv\nheaders=japanese",
        "[output]\nformat=csv\n[form]\ninput2=[invalid]",
    ] {
        let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = Config::parse(ini.as_bytes()).unwrap();
        let report = publish(inventory(1), &config, data.path(), share.path()).unwrap();
        let read = |index: usize| fs::read(&report.delivered[index]).unwrap();

        let hardware = import::hardware_csv(&read(0)).unwrap();
        assert_eq!(hardware.hardware, inventory(1).hardware);
        assert_eq!(hardware.hardware_no, "PC-001");
        assert_eq!(hardware.inputs[0].1, "12");
        assert_eq!(
            hardware.inputs.len(),
            if ini.contains("japanese") { 6 } else { 5 }
        );
        assert_eq!(hardware.collected_at, inventory(1).collected_at);

        let software = import::software_csv(&read(1)).unwrap();
        assert_eq!(software.len(), 6);
        assert_eq!(software[0].category, Category::Application);
        assert_eq!(software[0].version, "21.07");
        assert_eq!(software[3].category, Category::Hotfix);
        assert_eq!(software[5].category, Category::OperatingSystem);
    }
}

#[test]
fn a_run_is_one_english_workbook_by_default() {
    for (ini, inputs) in [
        ("", 6),
        ("[output]\nheaders=japanese\n[form]\ninput2=[invalid]", 5),
    ] {
        let (data, share) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = Config::parse(ini.as_bytes()).unwrap();
        let mut original = inventory(11);
        original.software[0].name = "=cmd|x\r\ny".into();
        let report = publish(original, &config, data.path(), share.path()).unwrap();
        let [file] = report.delivered.as_slice() else {
            panic!("{:?}", report.delivered);
        };
        assert_eq!(
            file.file_name().unwrap(),
            "DESKTOP-TEST_20220913164611.xlsx"
        );

        let (hardware, software) = import::workbook(&fs::read(file).unwrap()).unwrap();
        assert_eq!(hardware.hardware, inventory(1).hardware);
        assert_eq!(hardware.hardware_no, "PC-001");
        assert_eq!(hardware.inputs.len(), inputs);
        assert_eq!(hardware.inputs[0].1, "12");
        assert_eq!(hardware.collected_at, inventory(11).collected_at);
        if ini.is_empty() {
            assert_eq!(hardware.inputs[0].0, "Input 1");
        }
        assert_eq!(software.len(), 6);
        assert!(software.iter().any(|row| row.name == "=cmd|x  y"));
        assert_eq!(software[5].category, Category::OperatingSystem);
        assert_eq!(software[4].category, Category::Hotfix);
    }
}
