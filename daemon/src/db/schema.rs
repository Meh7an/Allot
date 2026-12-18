// @generated automatically by Diesel CLI.

diesel::table! {
    job_runs (id) {
        id -> BigInt,
        lease_id -> Nullable<BigInt>,
        fingerprint -> Text,
        command -> Text,
        cwd -> Text,
        declared_cores -> Float,
        declared_ram_mb -> BigInt,
        declared_gpu_pct -> Float,
        declared_vram_mb -> BigInt,
        declared_est_secs -> BigInt,
        peak_cores -> Float,
        avg_cores -> Float,
        peak_ram_mb -> BigInt,
        avg_ram_mb -> BigInt,
        peak_gpu_pct -> Float,
        avg_gpu_pct -> Float,
        peak_vram_mb -> BigInt,
        avg_vram_mb -> BigInt,
        started_at_ms -> BigInt,
        ended_at_ms -> BigInt,
        noise_avg_cpu_pct -> Nullable<Float>,
        noise_peak_cpu_pct -> Nullable<Float>,
        noise_avg_gpu_pct -> Nullable<Float>,
        noise_peak_gpu_pct -> Nullable<Float>,
        noise_quiet_at_start -> Nullable<Bool>,
        overlapped -> Bool,
        busy_cores -> Nullable<Float>,
        busy_gpu_pct -> Nullable<Float>,
        session -> Nullable<Text>,
        end_cause -> Nullable<Text>,
        lease_peak_ram_mb -> Nullable<BigInt>,
        ram_shrunk -> Bool,
    }
}

diesel::table! {
    lease_bindings (lease_id, tool_use_id) {
        lease_id -> BigInt,
        tool_use_id -> Text,
        bound_at_ms -> BigInt,
        root_pid -> Nullable<BigInt>,
        root_start_time -> Nullable<BigInt>,
        guard -> Bool,
    }
}

diesel::table! {
    lease_events (id) {
        id -> BigInt,
        lease_id -> BigInt,
        at_ms -> BigInt,
        from_state -> Nullable<Text>,
        to_state -> Text,
        reason -> Text,
    }
}

diesel::table! {
    lease_resizes (id) {
        id -> BigInt,
        lease_id -> BigInt,
        at_ms -> BigInt,
        from_cores -> Float,
        to_cores -> Float,
        cause -> Text,
        measured_cores -> Nullable<Float>,
        from_ram_mb -> Nullable<BigInt>,
        to_ram_mb -> Nullable<BigInt>,
        measured_ram_mb -> Nullable<BigInt>,
    }
}

diesel::table! {
    leases (id) {
        id -> BigInt,
        session_id -> Text,
        holder_pid -> BigInt,
        holder_pid_start_time -> BigInt,
        kind -> Text,
        state -> Text,
        class -> Nullable<Text>,
        cores -> Float,
        ram_mb -> BigInt,
        gpu_pct -> Float,
        vram_mb -> BigInt,
        est_secs -> BigInt,
        label -> Text,
        requested_at_ms -> BigInt,
        granted_at_ms -> Nullable<BigInt>,
        ended_at_ms -> Nullable<BigInt>,
        expires_at_ms -> BigInt,
        cwd -> Text,
        end_cause -> Nullable<Text>,
        asked_cores -> Nullable<Float>,
        min_cores -> Nullable<Float>,
        declared_cores -> Nullable<Float>,
        resize_hold -> Nullable<Text>,
        min_ram_mb -> Nullable<BigInt>,
        asked_ram_mb -> Nullable<BigInt>,
        auto_tool_use_id -> Nullable<Text>,
        auto_task_id -> Nullable<Text>,
        auto_agent_id -> Nullable<Text>,
    }
}

diesel::table! {
    meta (id) {
        id -> BigInt,
        first_session_at_ms -> Nullable<BigInt>,
    }
}

diesel::table! {
    notices (id) {
        id -> BigInt,
        session_id -> Text,
        kind -> Text,
        at_ms -> BigInt,
        delivered_at_ms -> Nullable<BigInt>,
        lease_id -> Nullable<BigInt>,
        since_ms -> Nullable<BigInt>,
        cores -> Nullable<Float>,
        process_pid -> Nullable<BigInt>,
        process_name -> Nullable<Text>,
        process_exe -> Nullable<Text>,
        resize_id -> Nullable<BigInt>,
    }
}

diesel::joinable!(job_runs -> leases (lease_id));
diesel::joinable!(lease_bindings -> leases (lease_id));
diesel::joinable!(lease_events -> leases (lease_id));
diesel::joinable!(lease_resizes -> leases (lease_id));
diesel::joinable!(notices -> lease_resizes (resize_id));
diesel::joinable!(notices -> leases (lease_id));

diesel::allow_tables_to_appear_in_same_query!(
    job_runs,
    lease_bindings,
    lease_events,
    lease_resizes,
    leases,
    meta,
    notices,
);
