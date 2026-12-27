use super::error::{CoreError, CoreResult, ErrorFix, ErrorKind};
use super::not_enough_memory;
use super::{AndroidError, HostProfile};

#[cfg(test)]
pub const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
const RUNNER_OVERHEAD: u64 = 300 * MIB;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AndroidHostMemory {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub low_memory: bool,
}

pub type HostMemory = AndroidHostMemory;

/// Result of checking a guest configuration's memory against this host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryCheck {
    pub memory_per_node_mib: u32,
    pub allowed: bool,
    pub needed_bytes: u64,
    pub available_bytes: Option<u64>,
    /// Hard block reason on constrained hosts.
    pub problem: Option<String>,
    /// Advisory warning when configured memory exceeds free RAM.
    pub warning: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AndroidMemoryAdmission {
    pub memory_per_node_mib: u32,
    pub allowed: bool,
    pub budget_bytes: u64,
    pub required_bytes: u64,
    pub problem: Option<String>,
}

/// Whether a machine of `engine` needs a PROM image the person supplies on Android.
pub fn requires_local_prom(engine: &str) -> bool {
    HostProfile::android()
        .user_firmware_engines
        .contains(&engine)
}

pub(super) fn altix350_gui_configuration(build: &origami_machine::Build) -> bool {
    build.target == "ia64"
        && build.id.product == "altix350"
        && build.id.population == [1]
        && build.id.processor.is_none()
        && build.id.modules.is_empty()
        && build.cpus == 1
}

pub(super) fn launch_problem(
    engine: &dyn origami_engine::Engine,
    build: &origami_machine::Build,
) -> Option<String> {
    if build.product == "altix350"
        && (engine.info().id != "qemu" || !altix350_gui_configuration(build))
    {
        return Some(
            AndroidError::ThisMachineIsntSupportedOnAndroid
                .text()
                .into(),
        );
    }
    engine.private_launch_problem(build)
}

pub fn required_memory_bytes(nodes: u32, memory_per_node_mib: u32) -> u64 {
    u64::from(nodes)
        .saturating_mul(u64::from(memory_per_node_mib))
        .saturating_mul(MIB)
        .saturating_add(RUNNER_OVERHEAD)
}

pub fn low_memory_warning(needed_bytes: u64, available_bytes: u64) -> String {
    if available_bytes == 0 {
        "This computer is low on free memory.".into()
    } else {
        format!(
            "Needs {} of memory, and {} is free.",
            super::disks::size_label(needed_bytes),
            super::disks::size_label(available_bytes),
        )
    }
}

/// Evaluate guest RAM against `memory`. Enforced hosts cap at half of total
/// RAM minus running reservations; advisory hosts warn above free RAM.
pub fn evaluate_memory(
    enforce: bool,
    memory: Option<HostMemory>,
    reserved_bytes: u64,
    nodes: u32,
    memory_per_node_mib: u32,
) -> MemoryCheck {
    let needed_bytes = required_memory_bytes(nodes, memory_per_node_mib);
    if enforce {
        let Some(mem) = memory else {
            return MemoryCheck {
                memory_per_node_mib,
                allowed: false,
                needed_bytes,
                available_bytes: None,
                problem: Some(
                    AndroidError::OrigamiCouldntCheckTheMemoryAvailable
                        .text()
                        .to_owned(),
                ),
                warning: None,
            };
        };
        let budget = if mem.low_memory || mem.total_bytes == 0 {
            0
        } else {
            mem.available_bytes
                .min((mem.total_bytes / 2).saturating_sub(reserved_bytes))
        };
        let allowed = needed_bytes <= budget;
        return MemoryCheck {
            memory_per_node_mib,
            allowed,
            needed_bytes,
            available_bytes: Some(budget),
            problem: (!allowed).then(|| {
                AndroidError::NeedsMoreMemoryThanThisDeviceHas
                    .text()
                    .to_owned()
            }),
            warning: None,
        };
    }
    let available_bytes = memory.map(|mem| {
        if mem.low_memory || mem.total_bytes == 0 {
            0
        } else {
            mem.available_bytes
        }
    });
    let warning = available_bytes
        .filter(|&avail| needed_bytes > avail)
        .map(|avail| low_memory_warning(needed_bytes, avail));
    MemoryCheck {
        memory_per_node_mib,
        allowed: true,
        needed_bytes,
        available_bytes,
        problem: None,
        warning,
    }
}

#[cfg(test)]
pub fn android_memory_budget(memory: AndroidHostMemory) -> u64 {
    if memory.low_memory || memory.total_bytes == 0 {
        return 0;
    }
    memory.available_bytes.min(memory.total_bytes / 2)
}

pub fn admit_memory(
    memory: AndroidHostMemory,
    nodes: u32,
    memory_per_node_mib: u32,
) -> AndroidMemoryAdmission {
    let check = evaluate_memory(true, Some(memory), 0, nodes, memory_per_node_mib);
    AndroidMemoryAdmission {
        memory_per_node_mib: check.memory_per_node_mib,
        allowed: check.allowed,
        budget_bytes: check.available_bytes.unwrap_or(0),
        required_bytes: check.needed_bytes,
        problem: check.problem,
    }
}

pub fn require_memory(
    memory: Option<AndroidHostMemory>,
    name: &str,
    nodes: u32,
    memory_per_node_mib: u32,
) -> CoreResult<()> {
    let Some(memory) = memory else {
        return Err(CoreError::new(
            ErrorKind::Invalid,
            AndroidError::OrigamiCouldntCheckTheMemoryAvailable.text(),
        ));
    };
    let admission = admit_memory(memory, nodes, memory_per_node_mib);
    if admission.allowed {
        return Ok(());
    }
    let message = not_enough_memory(name);
    Err(CoreError::new(ErrorKind::Invalid, message).with_fix(ErrorFix::OpenSettings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_budget_uses_available_memory_and_caps_it_at_half_of_ram() {
        let memory = AndroidHostMemory {
            total_bytes: 8 * GIB,
            available_bytes: 6 * GIB,
            low_memory: false,
        };
        assert_eq!(android_memory_budget(memory), 4 * GIB);

        let pressured = AndroidHostMemory {
            available_bytes: 3 * GIB,
            ..memory
        };
        assert_eq!(android_memory_budget(pressured), 3 * GIB);
    }

    #[test]
    fn admission_counts_nodes_and_runner_overhead_at_the_boundary() {
        let memory = AndroidHostMemory {
            total_bytes: 8 * GIB,
            available_bytes: 8 * GIB,
            low_memory: false,
        };

        assert!(admit_memory(memory, 1, 3796).allowed);
        assert!(!admit_memory(memory, 1, 3797).allowed);
        assert!(!admit_memory(memory, 2, 1900).allowed);
    }

    #[test]
    fn active_low_memory_pressure_disables_choices_with_the_core_reason() {
        let memory = AndroidHostMemory {
            total_bytes: 16 * GIB,
            available_bytes: 8 * GIB,
            low_memory: true,
        };

        let admission = admit_memory(memory, 1, 128);

        assert!(!admission.allowed);
        assert_eq!(
            admission.problem.as_deref(),
            Some("Needs more memory than this device has")
        );
    }

    #[test]
    fn create_admission_rejects_over_budget_memory() {
        let memory = AndroidHostMemory {
            total_bytes: 8 * GIB,
            available_bytes: 8 * GIB,
            low_memory: false,
        };
        assert!(require_memory(Some(memory), "Octane2", 1, 256).is_ok());
        assert!(require_memory(Some(memory), "Octane2", 1, 4096).is_err());
    }

    #[test]
    fn no_engine_needs_a_prom_from_the_person_on_android() {
        assert!(!requires_local_prom("iris"));
        assert!(!requires_local_prom("qemu"));
    }

    #[test]
    fn desktop_memory_check_warns_without_blocking() {
        let tight = HostMemory {
            total_bytes: 16 * GIB,
            available_bytes: GIB,
            low_memory: false,
        };
        let check = evaluate_memory(false, Some(tight), 0, 1, 2048);
        assert!(check.allowed);
        assert_eq!(check.problem, None);
        assert!(check
            .warning
            .as_deref()
            .is_some_and(|w| w.contains("Needs") && w.contains("is free")));

        let plenty = HostMemory {
            available_bytes: 8 * GIB,
            ..tight
        };
        assert_eq!(
            evaluate_memory(false, Some(plenty), 0, 1, 2048).warning,
            None
        );
    }

    #[test]
    fn altix350_android_memory_requires_at_least_4696mib() {
        let four_gb = AndroidHostMemory {
            total_bytes: 4 * GIB,
            available_bytes: 3 * GIB,
            low_memory: false,
        };
        assert!(require_memory(Some(four_gb), "Altix 350", 1, 2048).is_err());

        let just_short = AndroidHostMemory {
            total_bytes: 4695 * MIB,
            available_bytes: 4695 * MIB,
            low_memory: false,
        };
        assert!(!admit_memory(just_short, 1, 2048).allowed);
        let at_limit = AndroidHostMemory {
            total_bytes: 4696 * MIB,
            available_bytes: 4696 * MIB,
            low_memory: false,
        };
        assert!(admit_memory(at_limit, 1, 2048).allowed);

        let six_gb = AndroidHostMemory {
            total_bytes: 6 * GIB,
            available_bytes: 2400 * MIB,
            low_memory: false,
        };
        assert!(require_memory(Some(six_gb), "Altix 350", 1, 2048).is_ok());
    }
}
