//! Commands when this process is itself in a job object, as the RMA daemon
//! is. In a file of its own, because joining a job cannot be undone.
#![cfg(windows)]
#![allow(unsafe_code)]

mod shell_support;

use std::os::windows::process::CommandExt;
use std::time::Duration;

use shell_support::*;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, GetCurrentProcess,
};

fn join_a_job_that_can_be_left() {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: every result is checked, and the limits outlive the call.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        assert!(!job.is_null());
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        );
        assert_ne!(set, 0);
        assert_ne!(AssignProcessToJobObject(job, GetCurrentProcess()), 0);
    }
}

/// Not a test of its own: the command below runs it.
#[test]
#[ignore = "run by a_command_cannot_leave_its_job"]
fn leave() {
    let left = std::process::Command::new("cmd.exe")
        .args(["/c", "ping -n 60 127.0.0.1 > nul"])
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW)
        .spawn();
    println!("left the job: {}", left.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_cannot_leave_its_job() {
    join_a_job_that_can_be_left();
    let s = setup(Duration::from_secs(20));
    let exe = std::env::current_exe().unwrap();
    let exe = exe.to_str().unwrap().replace('\\', "/");
    let result = s
        .bash(&format!("'{exe}' --ignored --exact leave --nocapture"))
        .await;
    assert!(text(&result).contains("left the job: false"), "{result}");

    let command = beat("one");
    let run = s.bash(&command);
    let stop = async {
        beating(&s.path("one")).await;
        s.engine.stop_all().await;
        assert!(still(&s.path("one")).await);
    };
    let (result, ()) = tokio::join!(run, stop);
    assert!(text(&result).starts_with("Stopped"));
}
