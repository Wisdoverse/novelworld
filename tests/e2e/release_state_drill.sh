#!/usr/bin/env bash
# Release/rollback state-machine drill (H2 'compromised dependency/artifact'
# scope): proves, without a registry, that infra/docker/release.sh fails
# closed on every guard that runs before deployment. The image-level
# deployment itself (deploy_manifest: git checkout + compose pull of
# digest-pinned images) stays registry/CI-gated and is NOT exercised here;
# SECURITY.md 'Release Rollback' records that boundary.
#
# Runs standalone: no stack, no external network, no .release pollution (each
# case uses a fresh RELEASE_STATE_DIR and the fetch proof uses a local origin).
set -euo pipefail
cd "$(dirname "$0")/../.."

release=$(pwd)/infra/docker/release.sh
sha_a=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
sha_b=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

write_manifest() {
  local file=$1 sha=$2
  {
    printf 'RELEASE_VERSION=v1.0.0\n'
    printf 'RELEASE_GIT_SHA=%s\n' "$sha"
    for key in GATEWAY_IMAGE USER_SERVICE_IMAGE NOVEL_SERVICE_IMAGE \
      AGENT_SERVICE_IMAGE NARRATIVE_SERVICE_IMAGE FRONTEND_IMAGE \
      POSTGRES_IMAGE REDIS_IMAGE NGINX_IMAGE; do
      printf '%s=registry.example/novel@sha256:%064d\n' "$key" 0
    done
  } >"$file"
}

new_state() {
  local state
  state=$(mktemp -d "$work/state.XXXXXX")
  printf '%s\n' "$state"
}

expect_ok() {
  local label=$1 want=$2 status=0 output
  shift 2
  set +e
  output=$("$@" 2>&1)
  status=$?
  set -e
  if [ "$status" -ne 0 ]; then
    printf 'drill: FAIL %s: expected success, got exit %s:\n%s\n' "$label" "$status" "$output" >&2
    exit 1
  fi
  if [ -n "$want" ] && ! grep -Fq -- "$want" <<<"$output"; then
    printf 'drill: FAIL %s: expected [%s] in output, got:\n%s\n' "$label" "$want" "$output" >&2
    exit 1
  fi
  printf 'drill: ok   %s\n' "$label"
}

expect_fail() {
  local label=$1 want=$2 status=0 output
  shift 2
  set +e
  output=$("$@" 2>&1)
  status=$?
  set -e
  if [ "$status" -eq 0 ]; then
    printf 'drill: FAIL %s: expected failure, got exit 0:\n%s\n' "$label" "$output" >&2
    exit 1
  fi
  if ! grep -Fq -- "$want" <<<"$output"; then
    printf 'drill: FAIL %s: expected [%s] in output, got:\n%s\n' "$label" "$want" "$output" >&2
    exit 1
  fi
  printf 'drill: ok   %s (exit %s)\n' "$label" "$status"
}

# Static ordering is part of the migration safety contract even though this
# no-registry drill deliberately does not execute deploy_manifest.
narrative_quiesce_line=$(grep -nF 'compose stop --timeout 120 narrative-service' "$release" | cut -d: -f1)
candidate_client_line=$(grep -nF '    frontend nginx' "$release" | tail -n 1 | cut -d: -f1)
gate_fail_stop_line=$(grep -nF 'is fail-stopped with 5xx' "$release" | cut -d: -f1)
novel_quiesce_line=$(grep -nF 'compose stop --timeout 120 novel-service' "$release" | cut -d: -f1)
agent_quiesce_line=$(grep -nF 'compose stop --timeout 120 agent-service' "$release" | cut -d: -f1)
schema_transition_line=$(grep -nF 'mv -f "$transition_tmp" "$schema_transition_manifest"' "$release" | cut -d: -f1)
marker_sync_line=$(grep -nF 'sync # schema transition target durable before migration' "$release" | cut -d: -f1)
migrate_line=$(grep -nF 'compose run --rm --no-deps postgres-migrate # schema transition migration' "$release" | cut -d: -f1)
candidate_novel_start_line=$(grep -nF 'compose up -d --wait --wait-timeout 120 --no-build --no-deps novel-service' "$release" | cut -d: -f1)
upgrade_guard_line=$(grep -nF 'require_schema_safe_rollback "$current_manifest" "$candidate_tmp"' "$release" | cut -d: -f1)
upgrade_fetch_line=$(grep -nF 'fetch_release_history "$current_manifest" "$candidate_tmp"' "$release" | cut -d: -f1)
upgrade_install_line=$(grep -nF 'mv -f "$candidate_tmp" "$candidate_manifest"' "$release" | tail -n 1 | cut -d: -f1)
schema_transition_clear_count=$(grep -cF 'rm -f "$schema_transition_manifest"' "$release")
restore_deploy_line=$(grep -nF 'deploy_manifest "$current_manifest" false' "$release" | cut -d: -f1)
upgrade_restore_deploy_line=$(grep -nF 'deploy_manifest "$schema_transition_manifest" false' "$release" | head -n 1 | cut -d: -f1)
initial_restore_deploy_line=$(grep -nF 'deploy_manifest "$schema_transition_manifest" false' "$release" | tail -n 1 | cut -d: -f1)
upgrade_restore_promote_line=$(grep -nF 'promote_schema_transition' "$release" | tail -n 3 | head -n 1 | cut -d: -f1)
initial_restore_promote_line=$(grep -nF 'promote_schema_transition' "$release" | tail -n 2 | head -n 1 | cut -d: -f1)
restore_candidate_validation_line=$(grep -nF 'validate_transition_candidate' "$release" | tail -n 1 | cut -d: -f1)
restore_marker_fetch_line=$(grep -nF 'fetch_release_history "$current_manifest" "$schema_transition_manifest"' "$release" | cut -d: -f1)
restore_schema_guard_line=$(grep -nF 'require_schema_safe_rollback "$current_manifest" "$schema_transition_manifest"' "$release" | cut -d: -f1)
restore_initial_fetch_line=$(grep -nF 'fetch_release_history "$schema_transition_manifest"' "$release" | cut -d: -f1)
marked_restore_finalize_line=$(grep -nF 'finalize_schema_transition # marked restore' "$release" | cut -d: -f1)
current_restore_candidate_clear_line=$(grep -nF 'rm -f "$candidate_manifest" # discard unmarked stale candidate before restore' "$release" | cut -d: -f1)
current_restore_finalize_line=$(grep -nF 'finalize_schema_transition # current restore' "$release" | cut -d: -f1)
promotion_sync_line=$(grep -nE '^  sync$' "$release" | tail -n 2 | head -n 1 | cut -d: -f1)
schema_transition_clear_line=$(grep -nF 'rm -f "$schema_transition_manifest"' "$release" | cut -d: -f1)
clear_sync_line=$(grep -nE '^  sync$' "$release" | tail -n 1 | cut -d: -f1)
previous_promotion_line=$(grep -nF 'mv -f "$previous_tmp" "$previous_manifest"' "$release" | head -n 1 | cut -d: -f1)
current_install_line=$(grep -nF 'install -m 600 "$schema_transition_manifest" "$current_tmp"' "$release" | cut -d: -f1)
promotion_inputs_durable_line=$(grep -nF 'sync # promotion inputs must be durable before current promotion' "$release" | cut -d: -f1)
current_promotion_line=$(grep -nF 'mv -f "$current_tmp" "$current_manifest"' "$release" | head -n 1 | cut -d: -f1)
rollback_guard_line=$(grep -nF 'require_schema_safe_rollback "$current_manifest" "$previous_manifest"' "$release" | cut -d: -f1)
minimum_rollback_guard_line=$(grep -nF 'require_pre_minimum_rollback_ready "$current_manifest" "$previous_manifest"' "$release" | cut -d: -f1)
rollback_fetch_line=$(grep -nF 'fetch_release_history "$current_manifest" "$previous_manifest"' "$release" | cut -d: -f1)
rollback_deploy_line=$(grep -nF 'deploy_manifest "$previous_manifest" false' "$release" | cut -d: -f1)
rollback_candidate_clear_line=$(grep -nF 'rm -f "$candidate_manifest" # discard unmarked stale candidate before rollback' "$release" | cut -d: -f1)
rollback_promote_line=$(grep -nF 'promote_schema_transition # rollback' "$release" | cut -d: -f1)
rollback_finalize_line=$(grep -nF 'finalize_schema_transition # rollback' "$release" | cut -d: -f1)
rollback_current_temp_install_line=$(grep -nF 'install -m 600 "$rollback_current" "$current_tmp"' "$release" | cut -d: -f1)
rollback_previous_temp_install_line=$(grep -nF 'install -m 600 "$rollback_previous" "$previous_tmp"' "$release" | cut -d: -f1)
rollback_temp_sync_line=$(grep -nF 'sync # rollback replacement tempfiles durable before rename' "$release" | cut -d: -f1)
rollback_current_mv_line=$(grep -nF 'mv -f "$current_tmp" "$current_manifest"' "$release" | tail -n 1 | cut -d: -f1)
rollback_previous_mv_line=$(grep -nF 'mv -f "$previous_tmp" "$previous_manifest"' "$release" | tail -n 1 | cut -d: -f1)
rollback_pair_sync_line=$(grep -nF 'sync # rollback manifest pair durable before marker removal' "$release" | cut -d: -f1)
rollback_marker_remove_line=$(grep -nF 'rm -f "$rollback_marker"' "$release" | cut -d: -f1)
rollback_marker_remove_sync_line=$(grep -nF 'sync # rollback marker removal durable before staged cleanup' "$release" | cut -d: -f1)
rollback_staged_remove_line=$(grep -nF 'rm -f "$rollback_current" "$rollback_previous"' "$release" | cut -d: -f1)
rollback_staged_remove_sync_line=$(grep -nF 'sync # rollback staged cleanup durable' "$release" | cut -d: -f1)
adopt_guard_line=$(grep -nF 'require_schema_barriers_present "$candidate_tmp" "adopt target"' "$release" | cut -d: -f1)
adopt_fetch_line=$(grep -nF 'fetch_release_history "$candidate_tmp"' "$release" | cut -d: -f1)
adopt_deploy_line=$(grep -nF 'deploy_manifest "$candidate_manifest" true' "$release" | head -n 1 | cut -d: -f1)
gate_recovery_call_line=$(grep -nF '[[ "$confirmation" == "$release_sha" ]] || recover_client_after_gate_failure' "$release" | cut -d: -f1)
current_restore_line=$(grep -nF 'active_manifest="$current_manifest"' "$release" | head -n 1 | cut -d: -f1)
current_restore_up_line=$(grep -nF 'frontend nginx; then' "$release" | head -n 1 | cut -d: -f1)
current_restore_narrative_line=$(grep -nF 'narrative-service frontend nginx; then' "$release" | cut -d: -f1)
current_restore_fail_stop_line=$(grep -nF 'fail_stop_client "client contract gate was not confirmed and current client restore failed"' "$release" | cut -d: -f1)
current_restore_die_line=$(grep -nF 'die "client contract gate was not confirmed; current client was restored"' "$release" | cut -d: -f1)
adopt_fail_stop_line=$(grep -nF 'fail_stop_client "client contract gate was not confirmed and no current release exists"' "$release" | cut -d: -f1)
fail_stop_nginx_line=$(grep -nF 'compose stop --timeout 120 nginx' "$release" | cut -d: -f1)
fail_stop_frontend_line=$(grep -nF 'compose stop --timeout 120 frontend' "$release" | cut -d: -f1)
fail_stop_die_line=$(grep -nF 'die "$reason; client was stopped (fail-stopped)"' "$release" | cut -d: -f1)
cold_pull_line=$(grep -nF 'narrative-service gateway # qualification cold pull' "$release" | cut -d: -f1)
cold_marker_line=$(grep -nF 'qualification cold marker' "$release" | head -n 1 | cut -d: -f1)
cold_sync_line=$(grep -nF 'sync # qualification cold marker durable before first migration' "$release" | cut -d: -f1)
cold_postgres_line=$(grep -nF 'qualification cold postgres' "$release" | cut -d: -f1)
cold_migrate_line=$(grep -nF 'qualification cold migration' "$release" | cut -d: -f1)
cold_apps_line=$(grep -nF 'gateway frontend nginx # qualification cold applications' "$release" | cut -d: -f1)
cold_health_line=$(grep -nF 'qualification cold health' "$release" | cut -d: -f1)
[ -n "$narrative_quiesce_line" ] && [ -n "$agent_quiesce_line" ] \
  && [ -n "$candidate_client_line" ] \
  && [ -n "$gate_fail_stop_line" ] \
  && [ "$narrative_quiesce_line" -lt "$candidate_client_line" ] \
  && [ "$candidate_client_line" -lt "$gate_fail_stop_line" ] \
  && [ "$gate_fail_stop_line" -lt "$novel_quiesce_line" ] \
  && [ "$novel_quiesce_line" -lt "$agent_quiesce_line" ] \
  && [ -n "$schema_transition_line" ] \
  && [ "$agent_quiesce_line" -lt "$schema_transition_line" ] \
  && [ "$schema_transition_line" -lt "$marker_sync_line" ] \
  && [ "$marker_sync_line" -lt "$migrate_line" ] \
  && [ "$agent_quiesce_line" -lt "$migrate_line" ] \
  && [ "$migrate_line" -lt "$candidate_novel_start_line" ] \
  || { printf 'drill: FAIL candidate client is not fail-stopped from the old producer before migrations\n' >&2; exit 1; }
[ "$cold_pull_line" -lt "$cold_marker_line" ] \
  && [ "$cold_marker_line" -lt "$cold_sync_line" ] \
  && [ "$cold_sync_line" -lt "$cold_postgres_line" ] \
  && [ "$cold_postgres_line" -lt "$cold_migrate_line" ] \
  && [ "$cold_migrate_line" -lt "$cold_apps_line" ] \
  && [ "$cold_apps_line" -lt "$cold_health_line" ] \
  || { printf 'drill: FAIL qualification cold-start order is unsafe\n' >&2; exit 1; }
[ -n "$upgrade_guard_line" ] && [ "$upgrade_guard_line" -lt "$upgrade_install_line" ] \
  || { printf 'drill: FAIL schema downgrade guard does not precede candidate installation\n' >&2; exit 1; }
[ "$schema_transition_clear_count" -eq 1 ] \
  && [ "$promotion_sync_line" -lt "$schema_transition_clear_line" ] \
  && [ "$schema_transition_clear_line" -lt "$clear_sync_line" ] \
  || { printf 'drill: FAIL schema marker can clear before durable promotion\n' >&2; exit 1; }
[ -n "$previous_promotion_line" ] \
  && [ -n "$current_install_line" ] \
  && [ -n "$promotion_inputs_durable_line" ] \
  && [ -n "$current_promotion_line" ] \
  && [ "$current_install_line" -lt "$promotion_inputs_durable_line" ] \
  && [ "$previous_promotion_line" -lt "$promotion_inputs_durable_line" ] \
  && [ "$promotion_inputs_durable_line" -lt "$current_promotion_line" ] \
  || { printf 'drill: FAIL current can become durable before its previous release\n' >&2; exit 1; }
[ -n "$initial_restore_deploy_line" ] \
  && [ "$initial_restore_deploy_line" -lt "$initial_restore_promote_line" ] \
  && [ -n "$upgrade_restore_deploy_line" ] \
  && [ "$upgrade_restore_deploy_line" -lt "$upgrade_restore_promote_line" ] \
  && [ "$restore_candidate_validation_line" -lt "$upgrade_restore_deploy_line" ] \
  && [ "$restore_marker_fetch_line" -lt "$restore_schema_guard_line" ] \
  && [ "$restore_schema_guard_line" -lt "$upgrade_restore_deploy_line" ] \
  && [ "$restore_initial_fetch_line" -lt "$initial_restore_deploy_line" ] \
  && [ "$initial_restore_promote_line" -lt "$marked_restore_finalize_line" ] \
  && [ "$upgrade_restore_promote_line" -lt "$marked_restore_finalize_line" ] \
  || { printf 'drill: FAIL interrupted schema transition cannot roll forward before promotion\n' >&2; exit 1; }
[ -n "$restore_deploy_line" ] \
  && [ "$current_restore_candidate_clear_line" -lt "$restore_deploy_line" ] \
  && [ "$restore_deploy_line" -lt "$current_restore_finalize_line" ] \
  || { printf 'drill: FAIL normal restore can retain a stale candidate or pending marker\n' >&2; exit 1; }
[ -n "$rollback_guard_line" ] \
  && [ "$rollback_guard_line" -lt "$rollback_candidate_clear_line" ] \
  && [ -n "$minimum_rollback_guard_line" ] \
  && [ "$rollback_guard_line" -lt "$minimum_rollback_guard_line" ] \
  && [ "$minimum_rollback_guard_line" -lt "$rollback_candidate_clear_line" ] \
  && [ "$rollback_candidate_clear_line" -lt "$rollback_deploy_line" ] \
  && [ "$rollback_deploy_line" -lt "$rollback_promote_line" ] \
  && [ "$rollback_promote_line" -lt "$rollback_finalize_line" ] \
  || { printf 'drill: FAIL schema rollback guard does not precede deployment\n' >&2; exit 1; }
[ "$rollback_current_temp_install_line" -lt "$rollback_temp_sync_line" ] \
  && [ "$rollback_previous_temp_install_line" -lt "$rollback_temp_sync_line" ] \
  && [ "$rollback_temp_sync_line" -lt "$rollback_current_mv_line" ] \
  && [ "$rollback_temp_sync_line" -lt "$rollback_previous_mv_line" ] \
  && [ "$rollback_current_mv_line" -lt "$rollback_pair_sync_line" ] \
  && [ "$rollback_previous_mv_line" -lt "$rollback_pair_sync_line" ] \
  && [ "$rollback_pair_sync_line" -lt "$rollback_marker_remove_line" ] \
  && [ "$rollback_marker_remove_line" -lt "$rollback_marker_remove_sync_line" ] \
  && [ "$rollback_marker_remove_sync_line" -lt "$rollback_staged_remove_line" ] \
  && [ "$rollback_staged_remove_line" -lt "$rollback_staged_remove_sync_line" ] \
  || { printf 'drill: FAIL rollback pair or marker can outrun its durable recovery data\n' >&2; exit 1; }
[ -n "$adopt_guard_line" ] && [ "$adopt_guard_line" -lt "$adopt_deploy_line" ] \
  || { printf 'drill: FAIL schema adopt guard does not precede deployment\n' >&2; exit 1; }
[ -n "$adopt_fetch_line" ] && [ "$adopt_fetch_line" -lt "$adopt_guard_line" ] \
  && [ -n "$upgrade_fetch_line" ] && [ "$upgrade_fetch_line" -lt "$upgrade_guard_line" ] \
  && [ -n "$rollback_fetch_line" ] && [ "$rollback_fetch_line" -lt "$rollback_guard_line" ] \
  || { printf 'drill: FAIL trusted history is not fetched before every schema guard\n' >&2; exit 1; }
[ -n "$gate_recovery_call_line" ] \
  && [ -n "$current_restore_line" ] \
  && [ -n "$current_restore_narrative_line" ] \
  && [ "$current_restore_line" -lt "$current_restore_up_line" ] \
  && [ "$current_restore_up_line" -lt "$current_restore_fail_stop_line" ] \
  && [ "$current_restore_fail_stop_line" -lt "$current_restore_die_line" ] \
  && [ -n "$adopt_fail_stop_line" ] \
  && [ -n "$fail_stop_nginx_line" ] \
  && [ "$fail_stop_nginx_line" -lt "$fail_stop_frontend_line" ] \
  && [ "$fail_stop_frontend_line" -lt "$fail_stop_die_line" ] \
  || { printf 'drill: FAIL rejected client gate can exit before restore or fail-stop\n' >&2; exit 1; }
printf 'drill: ok   candidate client fail-stop, migration drain and downgrade barrier ordering\n'
printf 'drill: ok   rejected client gate restores current or stops candidate client before exit\n'

# Extract the real timer function so fake wall-clock corrections cannot affect it.
clock_function="$work/qualification-phase.sh"
sed -n '/^qualification_phase() {$/,/^}$/p' "$release" >"$clock_function"
clock_bin="$work/clock-bin"
mkdir -p "$clock_bin"
real_timer_python=$(command -v python3)
cat >"$clock_bin/date" <<'EOF'
#!/usr/bin/env bash
count=0
[[ ! -f "$DATE_CALLS" ]] || count=$(<"$DATE_CALLS")
count=$((count + 1))
printf '%s' "$count" >"$DATE_CALLS"
if ((count == 1)); then printf '1000\n'; else printf '999\n'; fi
EOF
cat >"$clock_bin/python3" <<'EOF'
#!/usr/bin/env bash
printf 'called\n' >>"$PYTHON_CALLS"
if [[ "${TIMER_FAIL:-false}" == true ]]; then
  printf 'stub timer failure\n' >&2
  exit 71
fi
exec "$REAL_TIMER_PYTHON" "$@"
EOF
chmod +x "$clock_bin/date" "$clock_bin/python3"
clock_calls="$work/python-calls"
date_calls="$work/date-calls"
nonqualification_output=$(PATH="$clock_bin:$PATH" PYTHON_CALLS="$clock_calls" DATE_CALLS="$date_calls" \
  bash -c 'qualification_scope=false; die() { exit 1; }; source "$1"; qualification_phase pull start' \
  _ "$clock_function")
[[ -z "$nonqualification_output" && ! -e "$clock_calls" && ! -e "$date_calls" ]] \
  || { printf 'drill: FAIL nonqualification phase invoked its clock or emitted a marker\n' >&2; exit 1; }
clock_output=$(PATH="$clock_bin:$PATH" REAL_TIMER_PYTHON="$real_timer_python" \
  PYTHON_CALLS="$clock_calls" DATE_CALLS="$date_calls" \
  bash -c 'qualification_scope=true; die() { printf "release: %s\\n" "$*" >&2; exit 1; }; source "$1"; qualification_phase pull start; qualification_phase pull end' \
  _ "$clock_function")
mapfile -t timer_records <<<"$clock_output"
start_record=${timer_records[0]:-}
end_record=${timer_records[1]:-}
[[ "$start_record" =~ ^qualification-phase\ pull\ start\ ([0-9]+)$ ]] \
  && start_ms=${BASH_REMATCH[1]}
[[ "$end_record" =~ ^qualification-phase\ pull\ end\ ([0-9]+)$ ]] \
  && end_ms=${BASH_REMATCH[1]}
[[ ${#timer_records[@]} -eq 2 && ${start_ms:-} =~ ^[0-9]+$ && ${end_ms:-} =~ ^[0-9]+$ ]] \
  && ((end_ms >= start_ms)) && [[ ! -e "$date_calls" ]] \
  || { printf 'drill: FAIL qualification phase used wall-clock time or reversed its timer\n' >&2; exit 1; }
printf 'drill: ok   qualification timer ignores reversing wall-clock time and skips nonqualification\n'

for fail_context in if negation; do
  marker="$work/timer-$fail_context-returned"
  output="$work/timer-$fail_context.stdout"
  error="$work/timer-$fail_context.stderr"
  if PATH="$clock_bin:$PATH" REAL_TIMER_PYTHON="$real_timer_python" \
      PYTHON_CALLS="$work/failing-python-calls" DATE_CALLS="$date_calls" \
      TIMER_FAIL=true bash -c '
        qualification_scope=true
        die() { printf "release: %s\\n" "$*" >&2; exit 1; }
        source "$1"
        if [[ "$2" == if ]]; then
          if qualification_phase pull start; then touch "$3"; fi
        else
          ! qualification_phase pull start || touch "$3"
        fi
      ' _ "$clock_function" "$fail_context" "$marker" >"$output" 2>"$error"; then
    printf 'drill: FAIL timer failure returned in %s context\n' "$fail_context" >&2
    exit 1
  fi
  grep -Fq 'release: qualification timer failed' "$error" \
    && [[ ! -e "$marker" && ! -s "$output" ]] \
    || { printf 'drill: FAIL timer failure was hidden in %s context\n' "$fail_context" >&2; exit 1; }
done
printf 'drill: ok   qualification timer failure aborts even in conditional contexts\n'

# --- validate: the manifest grammar fails closed ---
good=$(mktemp "$work/good.XXXXXX")
write_manifest "$good" "$sha_a"
expect_ok 'validate accepts a well-formed digest-pinned manifest' '' \
  "$release" validate "$good"

expect_ok 'qualification scope accepts an isolated loopback project' '' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
  RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
  "$release" validate "$good"
expect_ok 'qualification scope accepts a registration-bound v5 project' '' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789abcdef0123456789abcdef \
  RELEASE_CONTAINER_PREFIX=nwq-0123456789abcdef0123456789abcdef \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
  "$release" validate "$good"
expect_fail 'qualification scope rejects partial configuration' \
  'qualification scope requires project, prefix, bind, and port together' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 "$release" validate "$good"
expect_fail 'qualification scope rejects a production-like project' \
  'qualification project must match nwq-<10 or 32 lowercase hex>' env \
  RELEASE_COMPOSE_PROJECT=novelworld RELEASE_CONTAINER_PREFIX=novelworld \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
  "$release" validate "$good"
expect_fail 'qualification scope rejects a mismatched prefix' \
  'qualification container prefix must equal its project' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-9876543210 \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
  "$release" validate "$good"
expect_fail 'qualification scope rejects a non-loopback bind' \
  'qualification HTTP bind must be 127.0.0.1' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
  RELEASE_HTTP_BIND=0.0.0.0 RELEASE_HTTP_PORT=18080 \
  "$release" validate "$good"
expect_fail 'qualification scope rejects a privileged port' \
  'qualification HTTP port must be between 1024 and 65535' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=80 \
  "$release" validate "$good"
expect_fail 'qualification scope rejects an ambiguous leading-zero port' \
  'qualification HTTP port must be between 1024 and 65535' env \
  RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
  RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
  RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=018080 \
  "$release" validate "$good"

bad=$(mktemp "$work/bad.XXXXXX")
write_manifest "$bad" "$sha_a"
sed -i 's|^GATEWAY_IMAGE=.*|GATEWAY_IMAGE=registry.example/novel:latest|' "$bad"
expect_fail 'validate rejects a non-digest image' 'image is not an immutable digest' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
sed -i 's|^RELEASE_GIT_SHA=.*|RELEASE_GIT_SHA=short|' "$bad"
expect_fail 'validate rejects a malformed git SHA' 'invalid release git SHA' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
sed -i 's|^RELEASE_VERSION=.*|RELEASE_VERSION=.bad|' "$bad"
expect_fail 'validate rejects a malformed version' 'invalid release version' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
printf 'SURPRISE_KEY=value\n' >>"$bad"
expect_fail 'validate rejects an unknown key' 'unexpected manifest key: SURPRISE_KEY' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
printf 'RELEASE_GIT_SHA=%s\n' "$sha_b" >>"$bad"
expect_fail 'validate rejects a duplicate key' 'duplicate manifest key: RELEASE_GIT_SHA' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
printf 'GATEWAY_IMAGE=\n' >>"$bad"
expect_fail 'validate rejects an empty value' 'empty manifest value: GATEWAY_IMAGE' \
  "$release" validate "$bad"

write_manifest "$bad" "$sha_a"
sed -i '/^NOVEL_SERVICE_IMAGE=/d' "$bad"
expect_fail 'validate rejects a missing key' 'missing manifest key: NOVEL_SERVICE_IMAGE' \
  "$release" validate "$bad"

# A release artifact normally arrives before its commit exists in the local
# deployment clone. Prove the schema guard fetches that trusted remote history
# and reaches the human gate without touching Docker or the public network.
fetch_origin="$work/fetch-origin.git"
fetch_seed="$work/fetch-seed"
fetch_client="$work/fetch-client"
git init --bare "$fetch_origin" >/dev/null
git -C "$fetch_origin" symbolic-ref HEAD refs/heads/main
git init --initial-branch=main "$fetch_seed" >/dev/null
git -C "$fetch_seed" config user.name 'NovelWorld release drill'
git -C "$fetch_seed" config user.email 'release-drill@test.invalid'
printf 'base\n' >"$fetch_seed/README.md"
git -C "$fetch_seed" add README.md
git -C "$fetch_seed" commit -m base >/dev/null
git -C "$fetch_seed" remote add origin "$fetch_origin"
git -C "$fetch_seed" push -u origin main >/dev/null
git clone "$fetch_origin" "$fetch_client" >/dev/null
mkdir -p "$fetch_seed/infra/postgres/migrations"
printf '%s\n' '-- remote-only migration contract' \
  >"$fetch_seed/infra/postgres/migrations/0021_world_turn_memory_projection.sql"
printf '%s\n' '-- remote-only persona provenance contract' \
  >"$fetch_seed/infra/postgres/migrations/0024_persona_provenance.sql"
git -C "$fetch_seed" add \
  infra/postgres/migrations/0021_world_turn_memory_projection.sql \
  infra/postgres/migrations/0024_persona_provenance.sql
git -C "$fetch_seed" commit -m pre-chat-world >/dev/null
remote_pre_chat_world=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' 'release controls preserving the active 0021/0024 barriers' \
  >"$fetch_seed/release-control.txt"
git -C "$fetch_seed" add release-control.txt
git -C "$fetch_seed" commit -m control-only >/dev/null
remote_control=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only chat-world revision contract' \
  >"$fetch_seed/infra/postgres/migrations/0025_chat_world_revision.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0025_chat_world_revision.sql
git -C "$fetch_seed" commit -m pre-versioned-game-rules >/dev/null
remote_pre_game_rules=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only versioned basic game-rule contract' \
  >"$fetch_seed/infra/postgres/migrations/0030_versioned_game_rule_templates.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0030_versioned_game_rule_templates.sql
git -C "$fetch_seed" commit -m pre-world-source >/dev/null
remote_pre_world_source=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only same-world source contract' \
  >"$fetch_seed/infra/postgres/migrations/0036_world_source_progression.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0036_world_source_progression.sql
git -C "$fetch_seed" commit -m pre-zero-cost-diagnostic >/dev/null
remote_pre_zero_cost=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only zero-cost Diagnostic reservation contract' \
  >"$fetch_seed/infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql
git -C "$fetch_seed" commit -m pre-world-turn-completion >/dev/null
remote_pre_world_turn_completion=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only world-turn completion contract' \
  >"$fetch_seed/infra/postgres/migrations/0038_world_turn_completion_check.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0038_world_turn_completion_check.sql
git -C "$fetch_seed" commit -m pre-required-values >/dev/null
remote_pre_required_values=$(git -C "$fetch_seed" rev-parse HEAD)
printf '%s\n' '-- remote-only required choice and template value contract' \
  >"$fetch_seed/infra/postgres/migrations/0039_required_choice_and_template_values.sql"
git -C "$fetch_seed" add infra/postgres/migrations/0039_required_choice_and_template_values.sql
git -C "$fetch_seed" commit -m candidate >/dev/null
remote_candidate=$(git -C "$fetch_seed" rev-parse HEAD)
git -C "$fetch_seed" push origin main >/dev/null
if git -C "$fetch_client" cat-file -e "$remote_candidate^{commit}" 2>/dev/null; then
  printf 'drill: FAIL remote candidate unexpectedly existed before fetch\n' >&2
  exit 1
fi
remote_manifest=$(mktemp "$work/remote-candidate.XXXXXX")
write_manifest "$remote_manifest" "$remote_candidate"
remote_state=$(new_state)
expect_fail 'adopt fetches a remote-only candidate before the schema guard' \
  'manual recovery was not confirmed' bash -c \
  'cd "$1"; printf "NO\n" | RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$remote_state" "$release" "$remote_manifest"
git -C "$fetch_client" cat-file -e "$remote_candidate^{commit}"

post_0024_manifest=$(mktemp "$work/post-0024.XXXXXX")
control_manifest=$(mktemp "$work/control-only.XXXXXX")
write_manifest "$post_0024_manifest" "$remote_pre_chat_world"
write_manifest "$control_manifest" "$remote_control"
control_state=$(new_state)
cp "$post_0024_manifest" "$control_state/current.env"
expect_fail 'post-0024 control-only target retains existing barriers and omits 0025' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" upgrade "$4"' \
  _ "$fetch_client" "$control_state" "$release" "$control_manifest"

migration_state=$(new_state)
cp "$control_manifest" "$migration_state/current.env"
expect_fail 'control-only target can advance to the matching 0030 release' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" upgrade "$4"' \
  _ "$fetch_client" "$migration_state" "$release" "$remote_manifest"

pre_game_rules_manifest=$(mktemp "$work/pre-game-rules.XXXXXX")
write_manifest "$pre_game_rules_manifest" "$remote_pre_game_rules"
pre_game_rules_state=$(new_state)
expect_fail 'adopt requires migration 0030 after existing barriers' \
  'adopt target predates the versioned basic game-rule contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_game_rules_state" "$release" "$pre_game_rules_manifest"

pre_world_source_manifest=$(mktemp "$work/pre-world-source.XXXXXX")
write_manifest "$pre_world_source_manifest" "$remote_pre_world_source"
pre_world_source_state=$(new_state)
expect_fail 'adopt requires migration 0036 after existing barriers' \
  'adopt target predates the same-world source progression contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_world_source_state" "$release" "$pre_world_source_manifest"

pre_zero_cost_manifest=$(mktemp "$work/pre-zero-cost.XXXXXX")
write_manifest "$pre_zero_cost_manifest" "$remote_pre_zero_cost"
pre_zero_cost_state=$(new_state)
expect_fail 'adopt requires migration 0037 after existing barriers' \
  'adopt target predates the zero-cost Diagnostic reservation contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_zero_cost_state" "$release" "$pre_zero_cost_manifest"

pre_world_turn_completion_manifest=$(mktemp "$work/pre-world-turn-completion.XXXXXX")
write_manifest "$pre_world_turn_completion_manifest" "$remote_pre_world_turn_completion"
pre_world_turn_completion_state=$(new_state)
expect_fail 'adopt requires migration 0038 after existing barriers' \
  'adopt target predates the world-turn completion contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_world_turn_completion_state" "$release" \
  "$pre_world_turn_completion_manifest"

pre_required_values_manifest=$(mktemp "$work/pre-required-values.XXXXXX")
write_manifest "$pre_required_values_manifest" "$remote_pre_required_values"
pre_required_values_state=$(new_state)
expect_fail 'adopt requires migration 0039 after existing barriers' \
  'adopt target predates the required choice and template value contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_required_values_state" "$release" \
  "$pre_required_values_manifest"

pre_chat_world_manifest=$(mktemp "$work/pre-chat-world.XXXXXX")
write_manifest "$pre_chat_world_manifest" "$remote_pre_chat_world"
pre_chat_world_state=$(new_state)
expect_fail 'adopt requires migration 0025' \
  'adopt target predates the chat-world revision contract' \
  bash -c 'cd "$1"; RELEASE_STATE_DIR="$2" "$3" adopt "$4"' \
  _ "$fetch_client" "$pre_chat_world_state" "$release" "$pre_chat_world_manifest"

# A downloaded candidate is not evidence that its migration ran. Before the
# durable transition marker exists, restore reaches the current deployment
# preflight. Once migration may have started, the same pre-0020 current target
# can no longer run; restore must roll the exact marked release forward.
remote_base=$(git -C "$fetch_client" rev-parse "$remote_pre_chat_world^")
remote_restore_state=$(new_state)
remote_current=$(mktemp "$work/remote-current.XXXXXX")
write_manifest "$remote_current" "$remote_base"
cp "$remote_current" "$remote_restore_state/current.env"
cp "$remote_manifest" "$remote_restore_state/candidate.env"
expect_fail 'pre-migration candidate does not block current restore' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_restore_state" "$release"
cp "$remote_manifest" "$remote_restore_state/schema-transition.pending"
expect_fail 'migration-phase marker rolls forward instead of restoring a pre-0020 writer' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_restore_state" "$release"
rm -f "$remote_restore_state/candidate.env"
expect_fail 'migration-phase marker remains authoritative without candidate' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_restore_state" "$release"
cp "$remote_current" "$remote_restore_state/candidate.env"
expect_fail 'migration-phase marker rejects a different candidate' \
  'candidate release does not match the schema transition' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_restore_state" "$release"

# Initial adoption has no current release to restore. Once the durable marker
# exists, restore must roll the exact marked release forward (even if the
# downloaded candidate vanished) instead of wedging every state-machine entry.
remote_initial_state=$(new_state)
cp "$remote_manifest" "$remote_initial_state/schema-transition.pending"
cp "$remote_manifest" "$remote_initial_state/candidate.env"
expect_fail 'interrupted initial adoption reaches exact roll-forward preflight' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_initial_state" "$release"
rm -f "$remote_initial_state/candidate.env"
expect_fail 'initial adoption marker remains authoritative without candidate' \
  'production secrets file not found' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_initial_state" "$release"
cp "$remote_current" "$remote_initial_state/candidate.env"
expect_fail 'initial adoption rejects a candidate different from its marker' \
  'candidate release does not match the schema transition' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_initial_state" "$release"
rm -f "$remote_initial_state/candidate.env"
cp "$remote_current" "$remote_initial_state/previous.env"
expect_fail 'initial adoption marker rejects an impossible previous release' \
  'initial schema transition cannot coexist with a previous release' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_initial_state" "$release"
rm -f "$remote_initial_state/previous.env"
cp "$remote_current" "$remote_initial_state/schema-transition.pending"
expect_fail 'initial adoption marker must contain migration 0021' \
  'initial schema transition predates the world-memory projection contract' bash -c \
  'cd "$1"; RELEASE_STATE_DIR="$2" "$3" restore' \
  _ "$fetch_client" "$remote_initial_state" "$release"

# Exercise the successful half of initial-adoption recovery without a registry:
# real git/state transitions, with only Docker and health probes replaced by
# deterministic local successes. The missing candidate proves the marker alone
# is the durable target.
roll_repo="$work/initial-roll-forward-repo"
roll_bin="$work/initial-roll-forward-bin"
mkdir -p "$roll_repo" "$roll_bin"
git init --initial-branch=main "$roll_repo" >/dev/null
git -C "$roll_repo" config user.name 'NovelWorld release drill'
git -C "$roll_repo" config user.email 'release-drill@test.invalid'
printf '%s\n' '.env' >"$roll_repo/.gitignore"
printf '%s\n' 'services: {}' >"$roll_repo/docker-compose.yml"
git -C "$roll_repo" add .gitignore docker-compose.yml
git -C "$roll_repo" commit -m 'pre-0020 control fixture' >/dev/null
roll_base_sha=$(git -C "$roll_repo" rev-parse HEAD)
mkdir -p "$roll_repo/infra/postgres/migrations"
printf '%s\n' '-- initial roll-forward migration contract' \
  >"$roll_repo/infra/postgres/migrations/0021_world_turn_memory_projection.sql"
printf '%s\n' '-- initial persona provenance contract' \
  >"$roll_repo/infra/postgres/migrations/0024_persona_provenance.sql"
printf '%s\n' '-- initial chat-world revision contract' \
  >"$roll_repo/infra/postgres/migrations/0025_chat_world_revision.sql"
printf '%s\n' '-- initial versioned basic game-rule contract' \
  >"$roll_repo/infra/postgres/migrations/0030_versioned_game_rule_templates.sql"
printf '%s\n' '-- initial same-world source contract' \
  >"$roll_repo/infra/postgres/migrations/0036_world_source_progression.sql"
printf '%s\n' '-- initial zero-cost Diagnostic reservation contract' \
  >"$roll_repo/infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql"
printf '%s\n' '-- initial world-turn completion contract' \
  >"$roll_repo/infra/postgres/migrations/0038_world_turn_completion_check.sql"
printf '%s\n' '-- initial required choice and template value contract' \
  >"$roll_repo/infra/postgres/migrations/0039_required_choice_and_template_values.sql"
git -C "$roll_repo" add \
  infra/postgres/migrations/0039_required_choice_and_template_values.sql \
  infra/postgres/migrations/0038_world_turn_completion_check.sql \
  infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql \
  infra/postgres/migrations/0036_world_source_progression.sql \
  infra/postgres/migrations/0021_world_turn_memory_projection.sql \
  infra/postgres/migrations/0024_persona_provenance.sql \
  infra/postgres/migrations/0025_chat_world_revision.sql \
  infra/postgres/migrations/0030_versioned_game_rule_templates.sql
git -C "$roll_repo" commit -m 'initial roll-forward fixture' >/dev/null
roll_sha=$(git -C "$roll_repo" rev-parse HEAD)
printf '%s\n' 'post-0020 release fixture' >"$roll_repo/release-fixture.txt"
mkdir -p "$roll_repo/docs/adr"
printf '%s\n' '# Minimal bootstrap decision fixture' \
  >"$roll_repo/docs/adr/0002-minimal-bootstrap-and-deferred-runtime-configuration.md"
git -C "$roll_repo" add release-fixture.txt \
  docs/adr/0002-minimal-bootstrap-and-deferred-runtime-configuration.md
git -C "$roll_repo" commit -m 'post-0020 rollback fixture' >/dev/null
roll_new_sha=$(git -C "$roll_repo" rev-parse HEAD)
printf '%s\n' \
  'REDIS_PASSWORD=0123456789abcdef0123456789abcdef' \
  'LLM_API_KEY=' >"$roll_repo/.env"

cat >"$roll_bin/docker" <<'EOF'
#!/usr/bin/env bash
[ -z "${MOCK_DOCKER_LOG:-}" ] || printf '%s\n' "$*" >>"$MOCK_DOCKER_LOG"
if [[ -n "${MOCK_COLD_RESTORE_RUN:-}" ]]; then
  [[ "$1 $2 $3" == "compose --project-name nwq-0123456789" \
    && " $* " != *" --profile "* && -z "${COMPOSE_PROFILES+x}" ]] || exit 73
  case " $* " in
    *" stop "*)
      while [[ "$1" != stop ]]; do shift; done
      [[ "$*" == "stop --timeout 120 nginx frontend gateway user-service novel-service agent-service narrative-service" ]] \
        || exit 75
      printf 'stop\n' >>"$MOCK_COLD_RESTORE_RUN/steps"
      shift 3
      for service; do
        if [[ "${MOCK_COLD_RESTORE_FAILURE:-}" == stop \
          || ( "${MOCK_COLD_RESTORE_FAILURE:-}" == partial-stop && "$service" == frontend ) ]]; then
          printf 'mock cold restore %s failed\n' "$MOCK_COLD_RESTORE_FAILURE" >&2
          exit 74
        fi
        sed -i "/^$service\$/d" "$MOCK_COLD_RESTORE_RUNNING"
      done
      ;;
    *" up "*" postgres "|*" run --rm --no-deps postgres-migrate ")
      step=database
      [[ "${*: -1}" != postgres-migrate ]] || step=migration
      printf '%s\n' "$step" >>"$MOCK_COLD_RESTORE_RUN/steps"
      if [[ "${MOCK_COLD_RESTORE_FAILURE:-}" == "$step" ]]; then
        printf 'mock cold restore %s failed\n' "$step" >&2
        exit 76
      fi
      cmp -s "$RELEASE_STATE_DIR/schema-transition.pending" "$MOCK_COLD_RESTORE_RUN/synced" \
        || { printf 'mock cold restore marker is unsynced\n' >&2; exit 76; }
      if [[ "${*: -1}" == postgres-migrate ]]; then
        [[ ! -s "$MOCK_COLD_RESTORE_RUNNING" ]] \
          || { printf 'mock cold restore migrated with running applications\n' >&2; exit 77; }
        printf '%s\n' postgres-migrate >>"$MOCK_COLD_RESTORE_RUN/migrations"
      fi
      ;;
    *" up "*" --no-deps "*)
      while [[ "$1" != --no-deps ]]; do shift; done
      shift
      printf '%s\n' "$@" >>"$MOCK_COLD_RESTORE_RUNNING"
      ;;
  esac
fi
if [[ -n "${MOCK_NETWORK_SPY:-}" ]]; then
  python3 "$MOCK_NETWORK_SPY" "$@"
  status=$?
  [[ "$status" == 99 ]] || exit "$status"
fi
if [ -n "${MOCK_DOCKER_FAIL_MATCH:-}" ] \
  && [[ " $* " == *"$MOCK_DOCKER_FAIL_MATCH"* ]]; then
  exit 70
fi
if [[ -n "${MOCK_DIAGNOSTIC_PROFILE:-}" && " $* " == *" config --format json "* ]]; then
  python3 - "$@" <<'PY'
import json, os, pathlib, sys
args = sys.argv[1:]
manifest = pathlib.Path([args[i+1] for i, a in enumerate(args[:-1]) if a == '--env-file'][-1])
images = dict(line.split('=', 1) for line in manifest.read_text().splitlines())
services = {}
for service in ('user-service', 'novel-service', 'agent-service', 'narrative-service'):
    owner = service == 'user-service'
    env = {'LLM_DIAGNOSTIC_BUDGET_ID': os.environ['LLM_DIAGNOSTIC_BUDGET_ID'],
           'LLM_DIAGNOSTIC_PROFILE': os.environ['LLM_DIAGNOSTIC_PROFILE'],
           'USER_SERVICE_URL': 'http://127.0.0.1:8001' if owner else 'http://user-service:8001',
           'INTERNAL_SERVICE_TOKEN': '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'}
    if owner: env['LLM_DIAGNOSTIC_BUDGET_LIMITS'] = os.environ['LLM_DIAGNOSTIC_BUDGET_LIMITS']
    services[service] = {'environment': env, 'image': images[service.upper().replace('-', '_') + '_IMAGE']}
print(json.dumps({'services': services}))
PY
  exit $?
elif [[ -n "${MOCK_DIAGNOSTIC_PROFILE:-}" && " $* " == *" --diagnostic-budget-contract "* ]]; then
  printf '%064d\n' 0
  exit 0
elif [[ -n "${MOCK_DIAGNOSTIC_PROFILE:-}" && "$1" == start && "$2" == --attach ]]; then
  python3 - <<'PY'
import hashlib, json, os, pathlib
raw = pathlib.Path(os.environ['MOCK_DIAGNOSTIC_PROFILE']).read_bytes()
profile = json.loads(raw)
print(json.dumps({'contract': profile['contract'], 'profile': profile['profile'],
                  'profile_sha256': hashlib.sha256(raw).hexdigest()}))
PY
  exit $?
elif [[ -n "${MOCK_DIAGNOSTIC_PROFILE:-}" && " $* " == *" --provision-diagnostic-budget "* ]]; then
  python3 - <<'PY'
import json, os, pathlib
state = pathlib.Path(os.environ['RELEASE_STATE_DIR'])
marker = json.loads((state / 'diagnostic-provisioning.json').read_bytes())
assert marker['completed'] is False
assert marker['binding']['budget_id'] == os.environ['LLM_DIAGNOSTIC_BUDGET_ID']
with (state / 'mock-provisioned-once').open('x') as stream: stream.write('one invocation')
PY
  [ "$?" -eq 0 ] || exit 71
  [ "${MOCK_DIAGNOSTIC_PROVISION_FAILURE:-false}" = false ] || exit 72
  exit 0
fi
if [ "${MOCK_PROJECT_NONEMPTY:-false}" = true ] \
  && [[ " $* " == *" ps --all --quiet "* ]]; then
  printf 'existing-container\n'
elif [ "${1:-}" = inspect ]; then
  if [[ "$*" == *'.Config.Image'* ]]; then
    printf '%s\n' "${MOCK_REDIS_IMAGE:-registry.example/novel@sha256:0000000000000000000000000000000000000000000000000000000000000000}"
  else
    printf '%s\n' "${MOCK_REDIS_HEALTH:-healthy}"
  fi
elif [ "${1:-}" = exec ]; then
  case " $* " in
    *" "*-redis" "*)
      # Match the real probe's stdin read so pipe timing cannot reject the credential.
      IFS= read -r _ || exit 1
      [ "${MOCK_REDIS_AUTH:-ok}" = ok ] || exit 1
      ;;
    *" novel-user-service "*) [ "${MOCK_LLM_CONFIGURED:-false}" = true ] || exit 1 ;;
  esac
fi
exit 0
EOF
cat >"$roll_bin/curl" <<'EOF'
#!/usr/bin/env bash
[ -z "${MOCK_CURL_LOG:-}" ] || printf '%s\n' "$*" >>"$MOCK_CURL_LOG"
exit 0
EOF
cat >"$roll_bin/sync" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_FINAL_SYNC_DIR:-}" ]]; then
  marker="$RELEASE_STATE_DIR/schema-transition.pending"
  if cmp -s "$MOCK_PROMOTED_CURRENT" "$RELEASE_STATE_DIR/current.env" \
    && cmp -s "$MOCK_PROMOTED_PREVIOUS" "$RELEASE_STATE_DIR/previous.env" \
    && [[ ! -e "$RELEASE_STATE_DIR/candidate.env" ]]; then
    if [[ -f "$marker" ]]; then
      cmp -s "$MOCK_PROMOTED_CURRENT" "$marker" || exit 79
      cp "$marker" "$MOCK_FINAL_SYNC_DIR/pre-unlink-marker" || exit 79
      if [[ "$MOCK_FINAL_SYNC_FAILURE" == before-unlink ]]; then
        printf 'mock sync failed before marker unlink\n' >&2
        exit 80
      fi
      : >"$MOCK_FINAL_SYNC_DIR/promoted-pair"
    elif [[ -f "$MOCK_FINAL_SYNC_DIR/promoted-pair" && "$MOCK_FINAL_SYNC_FAILURE" == after-unlink ]]; then
      printf 'mock sync failed after marker unlink\n' >&2
      exit 81
    fi
  fi
fi
[ -z "${MOCK_GUARD_SYNC_LOG:-}" ] || printf 'sync\n' >>"$MOCK_GUARD_SYNC_LOG"
if [[ -n "${MOCK_COLD_RESTORE_RUN:-}" && -f "$RELEASE_STATE_DIR/schema-transition.pending" ]]; then
  printf 'sync\n' >>"$MOCK_COLD_RESTORE_RUN/steps"
  if [[ "${MOCK_COLD_RESTORE_FAILURE:-}" == sync ]]; then
    printf 'mock cold restore sync failed\n' >&2
    exit 78
  fi
  cp "$RELEASE_STATE_DIR/schema-transition.pending" "$MOCK_COLD_RESTORE_RUN/synced" || exit $?
fi
exit 0
EOF
cat >"$roll_bin/git" <<'EOF'
#!/usr/bin/env bash
if [[ -n "${MOCK_GIT_STATUS_LOG:-}" ]]; then
  case "${1:-}" in
    checkout)
      printf 'checkout\n' >>"$MOCK_GIT_STATUS_LOG"
      if [[ "$MOCK_GIT_HISTORY" == checkout ]]; then
        printf 'mock checkout failed\n' >&2
        exit 83
      fi
      ;;
    status)
      printf 'status\n' >>"$MOCK_GIT_STATUS_LOG"
      phase=pre
      if grep -Fqx checkout "$MOCK_GIT_STATUS_LOG"; then phase=post; fi
      case "$MOCK_GIT_HISTORY" in
        "$phase-dirty") printf '?? fixture\n'; exit 0 ;;
        "$phase-failed-output") printf '?? fixture\n'; exit 82 ;;
        "$phase-failed-empty") exit 82 ;;
      esac
      ;;
  esac
fi
exec "$MOCK_REAL_GIT" "$@"
EOF
export MOCK_REAL_GIT
MOCK_REAL_GIT=$(command -v git)
chmod +x "$roll_bin/docker" "$roll_bin/curl" "$roll_bin/sync" "$roll_bin/git"

roll_marker=$(mktemp "$work/roll-marker.XXXXXX")
write_manifest "$roll_marker" "$roll_sha"
roll_state=$(new_state)
cp "$roll_marker" "$roll_state/schema-transition.pending"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_state" "$release" restore
)
cmp -s "$roll_marker" "$roll_state/current.env" \
  || { printf 'drill: FAIL initial roll-forward promoted a different manifest\n' >&2; exit 1; }
test ! -e "$roll_state/schema-transition.pending" \
  || { printf 'drill: FAIL initial roll-forward left the schema marker\n' >&2; exit 1; }
test ! -e "$roll_state/candidate.env" \
  || { printf 'drill: FAIL initial roll-forward left a candidate\n' >&2; exit 1; }
test ! -e "$roll_state/previous.env" \
  || { printf 'drill: FAIL initial roll-forward invented a previous release\n' >&2; exit 1; }
grep -qx 'CACHE_MODE=redis' "$roll_repo/.env" \
  || { printf 'drill: FAIL legacy Redis environment did not persist redis mode\n' >&2; exit 1; }
printf 'drill: ok   interrupted initial adoption rolls exact marker forward and promotes atomically\n'

(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_state" \
    MOCK_REDIS_IMAGE=registry.example/redis@sha256:1111111111111111111111111111111111111111111111111111111111111111 \
    expect_fail 'restore rejects a running Redis image outside the manifest' \
      'running Redis image does not match the release manifest' \
      "$release" restore
)

scope_state=$(new_state)
cp "$roll_marker" "$scope_state/current.env"
scope_docker_log="$work/qualification-docker.log"
scope_curl_log="$work/qualification-curl.log"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$scope_state" \
    RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
    RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
    RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
    MOCK_DOCKER_LOG="$scope_docker_log" MOCK_CURL_LOG="$scope_curl_log" \
    "$release" restore
)
grep -Fq 'compose --project-name nwq-0123456789' "$scope_docker_log" \
  || { printf 'drill: FAIL qualification release did not use the isolated Compose project\n' >&2; exit 1; }
grep -Fq 'nwq-0123456789-postgres' "$scope_docker_log" \
  || { printf 'drill: FAIL qualification release inspected the production container prefix\n' >&2; exit 1; }
grep -Fq 'http://127.0.0.1:18080/health' "$scope_curl_log" \
  || { printf 'drill: FAIL qualification release probed outside its loopback port\n' >&2; exit 1; }
printf 'drill: ok   qualification release stays inside its project, prefix, and loopback port\n'

sed -i 's/^CACHE_MODE=.*/CACHE_MODE=postgres/' "$roll_repo/.env"
cold_nonempty_state=$(new_state)
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$cold_nonempty_state" \
    RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
    RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
    RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
    MOCK_PROJECT_NONEMPTY=true \
    expect_fail 'qualification cold adopt rejects an existing project container' \
      'qualification cold adopt requires an empty Compose project' \
      "$release" adopt "$roll_marker"
)

for failure in \
  ' ps --all --quiet ' \
  ' volume ls ' \
  ' network ls '
do
  cold_inspect_state=$(new_state)
  cold_inspect_log=$(mktemp "$work/qualification-inspect.XXXXXX")
  case "$failure" in
    *' ps '*) message='cannot inspect qualification Compose project' ;;
    *' volume '*) message='cannot inspect qualification project volumes' ;;
    *) message='cannot inspect qualification project networks' ;;
  esac
  (
    cd "$roll_repo"
    PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$cold_inspect_state" \
      RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
      RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
      RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
      MOCK_DOCKER_LOG="$cold_inspect_log" MOCK_DOCKER_FAIL_MATCH="$failure" \
      expect_fail 'qualification cold adopt fails closed when Docker inspection fails' \
        "$message" "$release" adopt "$roll_marker"
  )
  ! grep -Eq '(^| )(pull|up)( |$)' "$cold_inspect_log" \
    || { printf 'drill: FAIL cold adopt continued after Docker inspection failed\n' >&2; exit 1; }
done

cold_state=$(new_state)
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$cold_state" \
    RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
    RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
    RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
    "$release" adopt "$roll_marker"
)
cmp -s "$roll_marker" "$cold_state/current.env" \
  || { printf 'drill: FAIL qualification cold adopt promoted a different manifest\n' >&2; exit 1; }
test ! -e "$cold_state/schema-transition.pending" \
  || { printf 'drill: FAIL qualification cold adopt left a schema marker\n' >&2; exit 1; }
printf 'drill: ok   qualification cold adopt starts a fresh isolated release without a legacy gate\n'

# Seed a visible marker without a recorded sync. All managed cold applications
# are running as they can be after an interruption before first promotion.
marked_cold_apps="$work/marked-cold-apps"
printf '%s\n' agent-service frontend gateway narrative-service nginx novel-service user-service \
  >"$marked_cold_apps"

marked_cold_restore() (
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$marked_state" \
    RELEASE_COMPOSE_PROJECT=nwq-0123456789 \
    RELEASE_CONTAINER_PREFIX=nwq-0123456789 \
    RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080 \
    MOCK_COLD_RESTORE_RUN="$attempt" MOCK_COLD_RESTORE_RUNNING="$running" \
    COMPOSE_PROFILES=redis,local-embedding \
    MOCK_COLD_RESTORE_FAILURE="$1" MOCK_DOCKER_LOG="$attempt/docker" \
    MOCK_CURL_LOG="$attempt/curl" "$release" restore
)

for failure in stop partial-stop sync database migration; do
  marked_state=$(new_state)
  cp "$roll_marker" "$marked_state/schema-transition.pending"
  cp "$roll_marker" "$marked_state/candidate.env"
  running="$marked_state/mock-running"
  cp "$marked_cold_apps" "$running"
  attempt=$(mktemp -d "$work/marked-cold-attempt.XXXXXX")
  expect_fail "marked cold restore refuses a failed $failure" "mock cold restore $failure failed" \
    marked_cold_restore "$failure"
  cmp "$roll_marker" "$marked_state/schema-transition.pending"
  cmp "$roll_marker" "$marked_state/candidate.env"
  test ! -e "$marked_state/current.env"
  test ! -e "$marked_state/previous.env"
  case "$failure" in
    stop|partial-stop) steps=(stop) ;;
    sync) steps=(stop sync) ;;
    database) steps=(stop sync database) ;;
    migration) steps=(stop sync database migration) ;;
  esac
  diff -u <(printf '%s\n' "${steps[@]}") "$attempt/steps"
  if grep -E '(^| )(up|run)( |$)' "$attempt/docker" \
    | grep -Ev ' (up .* postgres|run --rm --no-deps postgres-migrate)$'; then
    printf 'drill: FAIL marked cold restore ran extra operations after %s failed\n' "$failure" >&2
    exit 1
  fi
  case "$failure" in
    stop) cmp "$marked_cold_apps" "$running"; test ! -e "$attempt/synced" ;;
    partial-stop)
      diff -u <(sed '/^nginx$/d' "$marked_cold_apps") "$running"
      test ! -e "$attempt/synced"
      ;;
    sync) test ! -s "$running"; test ! -e "$attempt/synced" ;;
    *) test ! -s "$running"; cmp "$roll_marker" "$attempt/synced" ;;
  esac
  test ! -e "$attempt/migrations"
  test ! -e "$attempt/curl"

  attempt=$(mktemp -d "$work/marked-cold-attempt.XXXXXX")
  expect_ok "marked cold restore retries after a failed $failure" 'qualification-phase readiness end' \
    marked_cold_restore ''
  diff -u <(printf '%s\n' stop sync database migration) <(head -n 4 "$attempt/steps")
  cmp "$roll_marker" "$marked_state/current.env"
  cmp "$roll_marker" "$attempt/synced"
  test ! -e "$marked_state/previous.env"
  test ! -e "$marked_state/candidate.env"
  test ! -e "$marked_state/schema-transition.pending"
  test "$(cat "$attempt/migrations")" = postgres-migrate
  diff -u "$marked_cold_apps" <(sort "$running")
  grep -Fxq -- '--fail --silent --show-error http://127.0.0.1:18080/health' "$attempt/curl"
  grep -Fxq -- '--fail --silent --show-error http://127.0.0.1:18080/ready' "$attempt/curl"
done

# Fixed IPAM overlay survives original base/candidate checkouts. Only Docker/IP
# reads and Compose commands are spies; Git, release adapter and state are real.
network_state=$(new_state)
network_log="$work/network-docker.log"
network_observed="$work/network-observed.json"
network_spy="$work/network-spy.py"
cat >"$network_spy" <<'PYNET'
import json, os, pathlib, sys
args = sys.argv[1:]
path = pathlib.Path(os.environ['MOCK_NETWORK_OBSERVED'])
project = os.environ['RELEASE_COMPOSE_PROJECT']
network = {'Id': 'a'*64, 'Name': project+'_novel-net', 'Driver':'bridge', 'Scope':'local',
           'Internal':False, 'EnableIPv6':False, 'Options':{},
           'Labels':{'com.docker.compose.project':project, 'com.docker.compose.network':'novel-net'},
           'IPAM':{'Config':[{'Subnet':os.environ['RELEASE_QUALIFICATION_SUBNET']}]}}
current = json.loads(path.read_bytes()) if path.exists() else None
if args == ['context', 'inspect']:
    print(json.dumps([{'Name':'default','Endpoints':{'docker':{'Host':'unix:///var/run/docker.sock'}}}]))
elif args[:1] == ['info']:
    print(json.dumps({'os':'linux','name':os.uname().nodename,'kernel':os.uname().release,
                      'distribution':'Linux','security':[]}))
elif args[:2] == ['network', 'ls']:
    if '--filter' not in args: print('c'*64)
    if current: print(current['Id'])
elif args[:2] == ['network', 'inspect']:
    default = {'Id':'c'*64,'Name':'bridge','Driver':'bridge','Scope':'local',
               'Options':{'com.docker.network.bridge.name':'docker0'},
               'IPAM':{'Config':[{'Subnet':'172.17.0.0/16','Gateway':'172.17.0.1'}]}}
    print(json.dumps([default] + ([current] if current else [])))
elif args[:1] == ['compose']:
    files = [args[i+1] for i, x in enumerate(args) if x == '-f']
    assert len(files) == 2
    expected = pathlib.Path(os.environ['RELEASE_STATE_DIR']) / 'qualification-network.yml'
    assert pathlib.Path(files[1]) == expected
    assert expected.read_text() == 'networks:\n  novel-net:\n    ipam:\n      config:\n        - subnet: '+os.environ['RELEASE_QUALIFICATION_SUBNET']+'\n'
    if any(x in args for x in ('up','run','create','start','restart')) and not current:
        path.write_text(json.dumps(network))
    sys.exit(99)
else:
    sys.exit(99)
PYNET
cat >"$roll_bin/ip" <<'EOF'
#!/usr/bin/env bash
printf '%s\n' '[{"dst":"default"},{"dst":"172.17.0.0/16","dev":"docker0","prefsrc":"172.17.0.1"}]'
EOF
chmod +x "$roll_bin/ip"
network_candidate="$work/network-candidate.env"
write_manifest "$network_candidate" "$roll_new_sha"
(
  cd "$roll_repo"
  export PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$network_state"
  export RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-0123456789
  export RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080
  export RELEASE_QUALIFICATION_SUBNET=10.2.3.0/28
  export MOCK_NETWORK_SPY="$network_spy" MOCK_NETWORK_OBSERVED="$network_observed" MOCK_DOCKER_LOG="$network_log"
  unset DOCKER_HOST DOCKER_CONTEXT
  "$release" adopt "$roll_marker"
  [[ "$(git rev-parse HEAD)" == "$roll_sha" && -z "$(git status --porcelain=v1)" ]]
  cp "$network_state/qualification-network.json" "$work/network-receipt-before"
  printf '%s\n' "$roll_new_sha" | "$release" upgrade "$network_candidate"
  [[ "$(git rev-parse HEAD)" == "$roll_new_sha" && -z "$(git status --porcelain=v1)" ]]
  cmp "$network_state/qualification-network.json" "$work/network-receipt-before"
  "$release" preflight "$network_candidate"
  # Deletion cannot turn a restart/upgrade into a second network creation.
  rm "$network_observed"
  expect_fail 'registered network disappearance blocks reuse' \
    'qualification network guard failed' "$release" preflight "$network_candidate"
)
[[ "$(git -C "$roll_repo" show "$roll_sha:docker-compose.yml")" == 'services: {}' ]]
printf 'drill: ok   fixed network overlay preserves clean original revisions and one network identity\n'

# Same real release entrypoint and filesystem state machine, mocked Docker only.
# This proves order/freeze semantics, NOT a container/DB/provider lifecycle.
diagnostic_profile="$(pwd)/tools/llm-budget/diagnostic-v1.json"
diagnostic_fixture_id=550e8400-e29b-41d4-a716-446655440000
diagnostic_fixture_limits='{"profile":"vision-journey-diagnostic-v1","max_attempts":2,"max_tokens":100,"max_cost_micro_cny":200,"expires_at":"2099-01-01T00:00:00Z"}'
for provision_failure in false true; do
  diagnostic_state=$(new_state)
  diagnostic_log=$(mktemp "$work/diagnostic-docker.XXXXXX")
  (
    cd "$roll_repo"
    export PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$diagnostic_state"
    export RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-0123456789
    export RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080
    export LLM_DIAGNOSTIC_BUDGET_ID="$diagnostic_fixture_id" LLM_DIAGNOSTIC_BUDGET_LIMITS="$diagnostic_fixture_limits"
    export MOCK_DIAGNOSTIC_PROFILE="$diagnostic_profile" MOCK_DOCKER_LOG="$diagnostic_log"
    export MOCK_DIAGNOSTIC_PROVISION_FAILURE="$provision_failure"
    if [[ "$provision_failure" == false ]]; then
      "$release" adopt "$roll_marker"
      "$release" preflight "$roll_marker"
    else
      expect_fail 'diagnostic uncertain provision freezes cold adoption' \
        'diagnostic provisioning uncertain; attempt frozen' "$release" adopt "$roll_marker"
      before_retry=$(wc -l < "$diagnostic_log")
      expect_fail 'diagnostic incomplete marker forbids a second adopt' \
        'diagnostic budget preflight failed' "$release" adopt "$roll_marker"
      expect_fail 'diagnostic incomplete marker forbids upgrade' \
        'diagnostic budget preflight failed' "$release" upgrade "$roll_marker"
      expect_fail 'diagnostic incomplete marker forbids rollback' \
        'diagnostic budget preflight failed' "$release" rollback "$roll_sha"
      (
        flock -n 8
        expect_fail 'diagnostic restore refuses before attempting the release lock' \
          'diagnostic budget cannot restore and resume' "$release" restore
      ) 8>"$diagnostic_state/release.lock"
      test "$(wc -l < "$diagnostic_log")" -eq "$before_retry"
    fi
  )
  python3 - "$diagnostic_state" "$diagnostic_log" "$provision_failure" <<'PY'
import json, pathlib, sys
state, log, failed = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), sys.argv[3] == 'true'
calls = log.read_text().splitlines()
probes = [i for i, call in enumerate(calls) if '--diagnostic-budget-contract' in call]
database = next(i for i, call in enumerate(calls) if ' up ' in call and call.endswith(' postgres'))
migration = next(i for i, call in enumerate(calls) if call.endswith('run --rm --no-deps postgres-migrate'))
provisions = [i for i, call in enumerate(calls) if '--provision-diagnostic-budget' in call]
assert len(probes) == (4 if failed else 8) and probes[3] < database < migration < provisions[0]
assert len(provisions) == 1
assert (state / 'mock-provisioned-once').read_text() == 'one invocation'
assert json.loads((state / 'diagnostic-provisioning.json').read_text())['completed'] is (not failed)
if failed:
    assert not (state / 'current.env').exists()
    assert not any(' up ' in call for call in calls[provisions[0] + 1:])
else:
    assert (state / 'current.env').is_file()
    assert any(' up ' in call for call in calls[provisions[0] + 1:])
PY
done
printf 'drill: ok   diagnostic probes precede migration and one-shot provisioning freezes uncertain outcomes\n'

roll_base_manifest=$(mktemp "$work/roll-base.XXXXXX")
write_manifest "$roll_base_manifest" "$roll_base_sha"

for scope in ordinary qualification; do
  for history in pre-{dirty,failed-empty,failed-output} checkout post-{dirty,failed-empty,failed-output} clean; do
    guard_state=$(new_state)
    cp "$roll_marker" "$guard_state/schema-transition.pending"
    if [[ "$scope" == ordinary ]]; then
      cp "$roll_base_manifest" "$guard_state/current.env"
    fi
    git -C "$roll_repo" checkout --quiet --detach "$roll_base_sha"
    case "$history" in
      *-dirty) message='working tree is not clean' ;;
      *-failed-*) message='cannot inspect working tree status' ;;
      checkout) message='mock checkout failed' ;;
    esac
    (
      cd "$roll_repo"
      export PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$guard_state"
      if [[ "$scope" == qualification ]]; then
        export RELEASE_COMPOSE_PROJECT=nwq-0123456789 RELEASE_CONTAINER_PREFIX=nwq-0123456789
        export RELEASE_HTTP_BIND=127.0.0.1 RELEASE_HTTP_PORT=18080
      fi
      export MOCK_GIT_STATUS_LOG="$guard_state/git" MOCK_GIT_HISTORY="$history"
      export MOCK_GUARD_SYNC_LOG="$guard_state/sync"
      export MOCK_DOCKER_LOG="$guard_state/docker" MOCK_CURL_LOG="$guard_state/curl"
      if [[ "$history" == clean ]]; then
        expect_ok "$scope restore with two clean status checks" '' "$release" restore
      else
        expect_fail "$scope restore stops at $history" "$message" "$release" restore
      fi
    )
    case "$history" in
      pre-*) steps=(status); expected_head=$roll_base_sha ;;
      checkout) steps=(status checkout); expected_head=$roll_base_sha ;;
      *) steps=(status checkout status); expected_head=$roll_sha ;;
    esac
    diff -u <(printf '%s\n' "${steps[@]}") "$guard_state/git"
    test "$(git -C "$roll_repo" rev-parse HEAD)" = "$expected_head"
    if [[ "$history" == clean ]]; then
      cmp "$roll_marker" "$guard_state/current.env"
      test ! -e "$guard_state/schema-transition.pending"
      grep -Fq 'run --rm --no-deps postgres-migrate' "$guard_state/docker"
      if [[ "$scope" == ordinary ]]; then
        cmp "$roll_base_manifest" "$guard_state/previous.env"
      else
        test ! -e "$guard_state/previous.env"
      fi
    else
      cmp "$roll_marker" "$guard_state/schema-transition.pending"
      test ! -e "$guard_state/previous.env"
      test ! -e "$guard_state/docker"
      test ! -e "$guard_state/curl"
      test ! -e "$guard_state/sync"
      if [[ "$scope" == ordinary ]]; then
        cmp "$roll_base_manifest" "$guard_state/current.env"
      else
        test ! -e "$guard_state/current.env"
      fi
    fi
  done
done

# The sync double observes the just-promoted pair and saves the real marker
# before unlink. The retry fixtures model both possible post-crash namespaces.
for boundary in before-unlink after-unlink; do
  sync_state=$(new_state)
  sync_log=$(mktemp -d "$work/final-sync.XXXXXX")
  cp "$roll_base_manifest" "$sync_state/current.env"
  cp "$roll_marker" "$sync_state/candidate.env"
  cp "$roll_marker" "$sync_state/schema-transition.pending"
  (
    cd "$roll_repo"
    PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$sync_state" \
      MOCK_FINAL_SYNC_DIR="$sync_log" MOCK_FINAL_SYNC_FAILURE="$boundary" \
      MOCK_PROMOTED_CURRENT="$roll_marker" MOCK_PROMOTED_PREVIOUS="$roll_base_manifest" \
      expect_fail "restore reports a failed sync $boundary" \
        "mock sync failed ${boundary/-/ marker }" "$release" restore
  )
  cmp "$roll_marker" "$sync_state/current.env"
  cmp "$roll_base_manifest" "$sync_state/previous.env"
  cmp "$roll_marker" "$sync_log/pre-unlink-marker"
  test ! -e "$sync_state/candidate.env"
  if [[ "$boundary" == before-unlink ]]; then
    cmp "$sync_log/pre-unlink-marker" "$sync_state/schema-transition.pending"
    test ! -e "$sync_log/promoted-pair"
    continue
  fi

  test -f "$sync_log/promoted-pair"
  test ! -e "$sync_state/schema-transition.pending"
  for recovered in without-marker with-marker; do
    retry_state=$(new_state)
    cp "$sync_state/current.env" "$sync_state/previous.env" "$retry_state/"
    manifest=current.env
    if [[ "$recovered" == with-marker ]]; then
      manifest=schema-transition.pending
      cp "$sync_log/pre-unlink-marker" "$retry_state/$manifest"
    fi
    (
      cd "$roll_repo"
      PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$retry_state" \
        MOCK_DOCKER_LOG="$retry_state/docker" MOCK_CURL_LOG="$retry_state/curl" \
        expect_ok "restore after final-sync failure $recovered" '' "$release" restore
    )
    cmp "$sync_state/current.env" "$retry_state/current.env"
    cmp "$sync_state/previous.env" "$retry_state/previous.env"
    test ! -e "$retry_state/schema-transition.pending"
    test ! -e "$retry_state/candidate.env"
    test "$(grep -cF -- "--env-file $retry_state/$manifest run --rm --no-deps postgres-migrate" "$retry_state/docker")" = 1
    grep -Fxq -- '--fail --silent --show-error http://localhost/health' "$retry_state/curl"
    grep -Fxq -- '--fail --silent --show-error http://localhost/ready' "$retry_state/curl"
  done
done

roll_upgrade_state=$(new_state)
cp "$roll_base_manifest" "$roll_upgrade_state/current.env"
cp "$roll_marker" "$roll_upgrade_state/schema-transition.pending"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_upgrade_state" "$release" restore
)
cmp -s "$roll_marker" "$roll_upgrade_state/current.env" \
  || { printf 'drill: FAIL upgrade roll-forward promoted a different manifest\n' >&2; exit 1; }
cmp -s "$roll_base_manifest" "$roll_upgrade_state/previous.env" \
  || { printf 'drill: FAIL upgrade roll-forward lost its previous release\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/schema-transition.pending" \
  || { printf 'drill: FAIL upgrade roll-forward left the schema marker\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/candidate.env" \
  || { printf 'drill: FAIL upgrade roll-forward left a candidate\n' >&2; exit 1; }
printf 'drill: ok   interrupted 0020 upgrade rolls exact marker forward with previous preserved\n'

# A crash after current promotion but before marker cleanup is schema-compatible:
# restore the now-current release and discard the stale matching candidate.
cp "$roll_marker" "$roll_upgrade_state/schema-transition.pending"
cp "$roll_marker" "$roll_upgrade_state/candidate.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_upgrade_state" "$release" restore
)
cmp -s "$roll_marker" "$roll_upgrade_state/current.env" \
  || { printf 'drill: FAIL post-promotion restore changed current\n' >&2; exit 1; }
cmp -s "$roll_base_manifest" "$roll_upgrade_state/previous.env" \
  || { printf 'drill: FAIL post-promotion restore changed previous\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/schema-transition.pending" \
  || { printf 'drill: FAIL post-promotion restore left the schema marker\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/candidate.env" \
  || { printf 'drill: FAIL post-promotion restore left the candidate\n' >&2; exit 1; }
printf 'drill: ok   post-promotion restore clears matching transition residue\n'

# A normal restore creates a temporary exact schema marker while migrations
# replay. A rejected-gate candidate is not authority and must be removed before
# that marker becomes durable, then the healthy restore must clear the marker.
roll_new_manifest=$(mktemp "$work/roll-new.XXXXXX")
write_manifest "$roll_new_manifest" "$roll_new_sha"
cp "$roll_new_manifest" "$roll_upgrade_state/candidate.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_upgrade_state" "$release" restore
)
cmp -s "$roll_marker" "$roll_upgrade_state/current.env" \
  || { printf 'drill: FAIL normal restore changed current\n' >&2; exit 1; }
cmp -s "$roll_base_manifest" "$roll_upgrade_state/previous.env" \
  || { printf 'drill: FAIL normal restore changed previous\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/candidate.env" \
  || { printf 'drill: FAIL normal restore retained a stale candidate\n' >&2; exit 1; }
test ! -e "$roll_upgrade_state/schema-transition.pending" \
  || { printf 'drill: FAIL normal restore left the schema marker\n' >&2; exit 1; }
printf 'drill: ok   normal restore clears stale candidate and exact schema marker\n'

# A healthy rollback uses the schema-transition promotion protocol itself: the
# target becomes current, the former current becomes previous, and no recovery
# authority or staged file remains.
roll_guard_state=$(new_state)
cp "$roll_new_manifest" "$roll_guard_state/current.env"
cp "$roll_marker" "$roll_guard_state/previous.env"
sed -i 's/^CACHE_MODE=.*/CACHE_MODE=postgres/' "$roll_repo/.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_guard_state" \
    expect_fail 'pre-minimum rollback rejects PostgreSQL cache mode before replacement' \
      'rollback target predates minimal bootstrap and requires CACHE_MODE=redis' \
      "$release" rollback "$roll_sha"
)
sed -i 's/^CACHE_MODE=.*/CACHE_MODE=redis/' "$roll_repo/.env"
sed -i 's/^REDIS_PASSWORD=.*/REDIS_PASSWORD=/' "$roll_repo/.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_guard_state" \
    expect_fail 'pre-minimum rollback rejects a half-selected Redis mode' \
      'CACHE_MODE=redis requires a URL-safe, non-placeholder REDIS_PASSWORD' \
      "$release" rollback "$roll_sha"
)
sed -i 's/^REDIS_PASSWORD=.*/REDIS_PASSWORD=0123456789abcdef0123456789abcdef/' "$roll_repo/.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" MOCK_REDIS_HEALTH=starting \
    RELEASE_STATE_DIR="$roll_guard_state" \
    expect_fail 'pre-minimum rollback requires healthy Redis' \
      'rollback target predates minimal bootstrap and requires healthy Redis' \
      "$release" rollback "$roll_sha"
)
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" MOCK_REDIS_AUTH=fail \
    RELEASE_STATE_DIR="$roll_guard_state" \
    expect_fail 'pre-minimum rollback authenticates with the persisted Redis credential' \
      'persisted Redis credential to authenticate' \
      "$release" rollback "$roll_sha"
)
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_guard_state" \
    expect_fail 'pre-minimum rollback requires an effective LLM configuration' \
      'current User Service did not prove a decryptable database LLM configuration' \
      "$release" rollback "$roll_sha"
)
test ! -e "$roll_guard_state/schema-transition.pending" \
  || { printf 'drill: FAIL rejected compatibility guard replaced services\n' >&2; exit 1; }

roll_override_state=$(new_state)
cp "$roll_new_manifest" "$roll_override_state/current.env"
cp "$roll_marker" "$roll_override_state/previous.env"
sed -i 's/^LLM_API_KEY=.*/LLM_API_KEY=sk-0123456789abcdef0123456789abcdef/' "$roll_repo/.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_override_state" \
    "$release" rollback "$roll_sha"
)
cmp -s "$roll_marker" "$roll_override_state/current.env" \
  || { printf 'drill: FAIL valid LLM environment override did not permit guarded rollback\n' >&2; exit 1; }
sed -i 's/^LLM_API_KEY=.*/LLM_API_KEY=/' "$roll_repo/.env"

roll_rollback_state=$(new_state)
cp "$roll_new_manifest" "$roll_rollback_state/current.env"
cp "$roll_marker" "$roll_rollback_state/previous.env"
cp "$roll_base_manifest" "$roll_rollback_state/candidate.env"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" MOCK_LLM_CONFIGURED=true RELEASE_STATE_DIR="$roll_rollback_state" \
    "$release" rollback "$roll_sha"
)
cmp -s "$roll_marker" "$roll_rollback_state/current.env" \
  || { printf 'drill: FAIL rollback did not promote its target\n' >&2; exit 1; }
cmp -s "$roll_new_manifest" "$roll_rollback_state/previous.env" \
  || { printf 'drill: FAIL rollback did not preserve the former current\n' >&2; exit 1; }
for residue in candidate.env schema-transition.pending rollback.pending \
  rollback-current.env rollback-previous.env; do
  test ! -e "$roll_rollback_state/$residue" \
    || { printf 'drill: FAIL healthy rollback left %s\n' "$residue" >&2; exit 1; }
done
printf 'drill: ok   healthy rollback promotes one durable pair without residue\n'

# Compatibility with a valid rollback.pending left by the old release script:
# acquire repairs that pair first, then the exact schema marker replays and
# clears normally.
roll_legacy_pending_state=$(new_state)
cp "$roll_new_manifest" "$roll_legacy_pending_state/current.env"
cp "$roll_marker" "$roll_legacy_pending_state/previous.env"
cp "$roll_marker" "$roll_legacy_pending_state/rollback-current.env"
cp "$roll_new_manifest" "$roll_legacy_pending_state/rollback-previous.env"
cp "$roll_marker" "$roll_legacy_pending_state/schema-transition.pending"
: >"$roll_legacy_pending_state/rollback.pending"
(
  cd "$roll_repo"
  PATH="$roll_bin:$PATH" RELEASE_STATE_DIR="$roll_legacy_pending_state" "$release" restore
)
cmp -s "$roll_marker" "$roll_legacy_pending_state/current.env" \
  || { printf 'drill: FAIL legacy rollback recovery changed the exact target\n' >&2; exit 1; }
cmp -s "$roll_new_manifest" "$roll_legacy_pending_state/previous.env" \
  || { printf 'drill: FAIL legacy rollback recovery lost the former current\n' >&2; exit 1; }
for residue in schema-transition.pending rollback.pending \
  rollback-current.env rollback-previous.env; do
  test ! -e "$roll_legacy_pending_state/$residue" \
    || { printf 'drill: FAIL legacy rollback recovery left %s\n' "$residue" >&2; exit 1; }
done
printf 'drill: ok   legacy rollback marker converges through exact schema restore\n'

# --- upgrade pre-flights: basic manifest/infra guards fire before fetch ---
state=$(new_state)
current=$(mktemp "$work/current.XXXXXX")
candidate=$(mktemp "$work/candidate.XXXXXX")
write_manifest "$current" "$sha_a"
write_manifest "$candidate" "$sha_a"
cp "$current" "$state/current.env"
cp "$current" "$state/schema-transition.pending"
RELEASE_STATE_DIR=$state expect_fail 'upgrade refuses while a schema transition is pending' \
  'schema transition is pending; use restore' "$release" upgrade "$candidate"
rm -f "$state/schema-transition.pending"
RELEASE_STATE_DIR=$state expect_ok 'upgrade reports the manifest is already current' 'release: already current' \
  "$release" upgrade "$candidate"

write_manifest "$candidate" "$sha_a"
sed -i 's|^GATEWAY_IMAGE=.*|GATEWAY_IMAGE=registry.example/novel@sha256:1111111111111111111111111111111111111111111111111111111111111111|' "$candidate"
RELEASE_STATE_DIR=$state expect_fail 'upgrade rejects a divergent manifest for the current SHA' \
  'current release SHA has a different manifest' "$release" upgrade "$candidate"

write_manifest "$candidate" "$sha_b"
sed -i 's|^POSTGRES_IMAGE=.*|POSTGRES_IMAGE=registry.example/postgres@sha256:2222222222222222222222222222222222222222222222222222222222222222|' "$candidate"
RELEASE_STATE_DIR=$state expect_fail 'upgrade rejects infrastructure changes' \
  'POSTGRES_IMAGE changed; use the separately approved infrastructure procedure' \
  "$release" upgrade "$candidate"

# Exercise every committed application-semantic barrier against its direct
# ancestor. In an uncommitted worktree, static ordering still runs and CI will
# execute the real-history case after the migration enters the commit.
while IFS='|' read -r barrier migration_number contract; do
  if git cat-file -e "HEAD:$barrier" 2>/dev/null; then
    introduced=$(git log --diff-filter=A --format=%H -- "$barrier" | tail -n 1)
    before_introduction=$(git rev-parse "$introduced^")
    after_introduction=$(git rev-parse HEAD)
    schema_error="rollback target predates the $contract contract"
    schema_current=$(mktemp "$work/schema-current.XXXXXX")
    schema_candidate=$(mktemp "$work/schema-candidate.XXXXXX")

    state_schema=$(new_state)
    write_manifest "$schema_current" "$after_introduction"
    write_manifest "$schema_candidate" "$before_introduction"
    cp "$schema_current" "$state_schema/current.env"
    RELEASE_STATE_DIR=$state_schema expect_fail "upgrade cannot cross migration $migration_number backwards" \
      "$schema_error" "$release" upgrade "$schema_candidate"

    state_schema_adopt=$(new_state)
    RELEASE_STATE_DIR=$state_schema_adopt expect_fail "adopt cannot predate migration $migration_number" \
      "adopt target predates the $contract contract" \
      "$release" adopt "$schema_candidate"

    state_schema_rollback=$(new_state)
    cp "$schema_current" "$state_schema_rollback/current.env"
    cp "$schema_candidate" "$state_schema_rollback/previous.env"
    rollback_docker_log=$(mktemp "$work/rollback-docker.XXXXXX")
    rollback_head=$(git rev-parse HEAD)
    PATH="$roll_bin:$PATH" MOCK_DOCKER_LOG=$rollback_docker_log \
      RELEASE_STATE_DIR=$state_schema_rollback expect_fail "rollback cannot cross migration $migration_number" \
      "$schema_error" "$release" rollback "$before_introduction"
    # The guard runs before checkout, any service stop, and the transition marker.
    if [ "$(git rev-parse HEAD)" != "$rollback_head" ] \
      || [ -s "$rollback_docker_log" ] \
      || [ -e "$state_schema_rollback/schema-transition.pending" ] \
      || ! cmp -s "$schema_current" "$state_schema_rollback/current.env"; then
      printf 'drill: FAIL rollback across migration %s changed state before rejection\n' \
        "$migration_number" >&2
      exit 1
    fi

    state_schema_restore_backwards=$(new_state)
    cp "$schema_current" "$state_schema_restore_backwards/current.env"
    cp "$schema_candidate" "$state_schema_restore_backwards/schema-transition.pending"
    RELEASE_STATE_DIR=$state_schema_restore_backwards expect_fail "marked restore cannot cross migration $migration_number backwards" \
      "$schema_error" "$release" restore
  else
    printf 'drill: skip real-history barrier %s until it is committed\n' "$migration_number"
  fi
done <<'EOF'
infra/postgres/migrations/0021_world_turn_memory_projection.sql|0021|world-memory projection
infra/postgres/migrations/0024_persona_provenance.sql|0024|persona-provenance
infra/postgres/migrations/0025_chat_world_revision.sql|0025|chat-world revision
infra/postgres/migrations/0030_versioned_game_rule_templates.sql|0030|versioned basic game-rule
infra/postgres/migrations/0036_world_source_progression.sql|0036|same-world source progression
infra/postgres/migrations/0037_diagnostic_zero_cost_reservation.sql|0037|zero-cost Diagnostic reservation
infra/postgres/migrations/0038_world_turn_completion_check.sql|0038|world-turn completion
infra/postgres/migrations/0039_required_choice_and_template_values.sql|0039|required choice and template value
EOF

if git cat-file -e "HEAD:infra/postgres/migrations/0021_world_turn_memory_projection.sql" 2>/dev/null; then
  state_schema_restore=$(new_state)
  write_manifest "$schema_candidate" "$(git rev-parse "$(git log --diff-filter=A --format=%H -- infra/postgres/migrations/0021_world_turn_memory_projection.sql | tail -n 1)^")"
  write_manifest "$schema_current" "$(git rev-parse HEAD)"
  cp "$schema_candidate" "$state_schema_restore/current.env"
  cp "$schema_current" "$state_schema_restore/schema-transition.pending"
  RELEASE_STATE_DIR=$state_schema_restore expect_fail 'restore rolls a marked migration forward instead of reviving an older current' \
    'production secrets file not found' "$release" restore
fi

# --- rollback pre-flights ---
RELEASE_STATE_DIR=$state expect_fail 'rollback rejects a malformed SHA argument' 'invalid rollback git SHA' \
  "$release" rollback not-a-sha
cp "$current" "$state/schema-transition.pending"
RELEASE_STATE_DIR=$state expect_fail 'rollback cannot bypass a pending schema transition as already current' \
  'schema transition is pending; use restore' "$release" rollback "$sha_a"
test -e "$state/schema-transition.pending" \
  || { printf 'drill: FAIL already-current rollback removed the schema marker\n' >&2; exit 1; }
rm -f "$state/schema-transition.pending"
RELEASE_STATE_DIR=$state expect_ok 'rollback reports the target is already current' \
  'release: rollback target already current' "$release" rollback "$sha_a"

state2=$(new_state)
cp "$current" "$state2/current.env"
RELEASE_STATE_DIR=$state2 expect_fail 'rollback fails when no previous release exists' 'manifest not readable' \
  "$release" rollback "$sha_b"

previous=$(mktemp "$work/previous.XXXXXX")
write_manifest "$previous" "$sha_a"
cp "$previous" "$state2/previous.env"
RELEASE_STATE_DIR=$state2 expect_fail 'rollback rejects a previous SHA mismatch' \
  'previous release does not match rollback target' "$release" rollback "$sha_b"

write_manifest "$previous" "$sha_b"
sed -i 's|^NGINX_IMAGE=.*|NGINX_IMAGE=registry.example/nginx@sha256:3333333333333333333333333333333333333333333333333333333333333333|' "$previous"
cp "$previous" "$state2/previous.env"
RELEASE_STATE_DIR=$state2 expect_fail 'rollback rejects infrastructure changes' \
  'NGINX_IMAGE changed; use the separately approved infrastructure procedure' \
  "$release" rollback "$sha_b"

# --- interrupted-rollback recovery ---
state3=$(new_state)
write_manifest "$current" "$sha_a"
write_manifest "$previous" "$sha_b"
cp "$current" "$state3/rollback-current.env"
cp "$previous" "$state3/rollback-previous.env"
: >"$state3/rollback.pending"
RELEASE_STATE_DIR=$state3 expect_ok 'an interrupted rollback recovers before the command' \
  'release: rollback target already current' "$release" rollback "$sha_a"
test ! -e "$state3/rollback.pending" || { printf 'drill: FAIL pending marker survived recovery\n' >&2; exit 1; }
test ! -e "$state3/rollback-current.env" || { printf 'drill: FAIL rollback-current survived recovery\n' >&2; exit 1; }
test ! -e "$state3/rollback-previous.env" || { printf 'drill: FAIL rollback-previous survived recovery\n' >&2; exit 1; }
cmp -s "$current" "$state3/current.env" || { printf 'drill: FAIL recovered current mismatch\n' >&2; exit 1; }
cmp -s "$previous" "$state3/previous.env" || { printf 'drill: FAIL recovered previous mismatch\n' >&2; exit 1; }
printf 'drill: ok   recovered current/previous matches the rollback pair\n'

state4=$(new_state)
: >"$state4/rollback.pending"
RELEASE_STATE_DIR=$state4 expect_fail 'a wedged recovery marker fails closed' 'manifest not readable' \
  "$release" rollback "$sha_a"
test -e "$state4/rollback.pending" || { printf 'drill: FAIL wedged marker did not survive\n' >&2; exit 1; }
printf 'drill: ok   wedged marker survives for operator clearing\n'

# --- lock exclusion and adopt/restore guards ---
state5=$(new_state)
cp "$current" "$state5/current.env"
RELEASE_STATE_DIR=$state5 expect_fail 'adopt refuses when release state exists' \
  'release state already exists; use upgrade' "$release" adopt "$candidate"

state6=$(new_state)
RELEASE_STATE_DIR=$state6 expect_fail 'restore refuses without a current manifest' 'manifest not readable' \
  "$release" restore

state7=$(new_state)
cp "$current" "$state7/current.env"
(
  exec 9>"$state7/release.lock"
  flock -n 9
  : >"$state7/lock-held"
  sleep 5
) &
holder=$!
for _ in $(seq 1 20); do
  [ -e "$state7/lock-held" ] && break
  sleep 0.1
done
test -e "$state7/lock-held" || { printf 'drill: FAIL lock holder never acquired the lock\n' >&2; exit 1; }
RELEASE_STATE_DIR=$state7 expect_fail 'a held release lock excludes concurrent operations' \
  'another release operation is running' "$release" restore
wait "$holder"

printf 'drill: release state-machine drill passed\n'
