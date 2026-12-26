//! Opt-in source projection and monotonic progress over disposable PostgreSQL and real routes.
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use novel_service::{
    domain::repositories::{ChapterRepository, ReadingProgressRepository},
    infrastructure::persistence::{
        chapter_pg_repo::ChapterPgRepository, pg_progress_repo::PgReadingProgressRepository,
    },
    interface::http::router,
};
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

#[path = "support/http_state.rs"]
mod http_state;

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    user: Option<Uuid>,
    internal: bool,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(user) = user {
        req = req.header("X-User-Id", user.to_string());
    }
    if internal {
        req = req.header("X-Internal-Service-Token", "expected-token");
    }
    let body = match body {
        Some(body) => {
            req = req.header("Content-Type", "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let response = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    if path.ends_with("/saved")
        || path.ends_with("/relationships/source-v1")
        || path.starts_with("/characters/")
        || path.split('?').next().unwrap().ends_with("/characters")
    {
        assert_eq!(response.headers()["cache-control"], "private, no-store");
    }
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn evidence(chapters: &[i32]) -> Value {
    json!({"confidence":1.0,"provenance":chapters.iter().map(|chapter| json!({"chapter_number":chapter,"excerpt":"synthetic authority"})).collect::<Vec<_>>()})
}

#[tokio::test]
#[ignore = "requires explicitly disposable TEST_DATABASE_URL; run with --ignored"]
async fn source_relationship_routes_use_owned_chapters_and_independent_reader_progress() {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&std::env::var("TEST_DATABASE_URL").expect("provide disposable PostgreSQL"))
        .await
        .unwrap();
    let owner = Uuid::new_v4();
    let reader = Uuid::new_v4();
    let outsider = Uuid::new_v4();
    for user in [owner, reader, outsider] {
        sqlx::query("INSERT INTO users (id,email,password_hash) VALUES ($1,$2,'synthetic')")
            .bind(user)
            .bind(format!("relations-{user}@test.invalid"))
            .execute(&pool)
            .await
            .unwrap();
    }
    let novel = Uuid::new_v4();
    sqlx::query("INSERT INTO novels (id,user_id,title,total_chapters,status,world_summary) VALUES ($1,$2,'Synthetic relationships',3,'ready'::novel_status,'private future world summary')")
        .bind(novel).bind(owner).execute(&pool).await.unwrap();
    for user in [owner, reader] {
        sqlx::query("INSERT INTO user_novels (user_id,novel_id) VALUES ($1,$2)")
            .bind(user)
            .bind(novel)
            .execute(&pool)
            .await
            .unwrap();
    }
    let sources = [
        "Alice and Bob founded the library. The caretaker answered.",
        "Alice and Bob opened its doors.",
        "Cora met Alice. Alice and Bob ended their alliance.",
    ];
    for (index, content) in sources.iter().enumerate() {
        sqlx::query("INSERT INTO chapters (novel_id,chapter_number,content) VALUES ($1,$2,$3)")
            .bind(novel)
            .bind(index as i32 + 1)
            .bind(content)
            .execute(&pool)
            .await
            .unwrap();
    }
    let other_novel = Uuid::new_v4();
    sqlx::query("INSERT INTO novels (id,user_id,title,total_chapters,status) VALUES ($1,$2,'Other source',4,'ready'::novel_status)")
        .bind(other_novel).bind(owner).execute(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO chapters (novel_id,chapter_number,content) VALUES ($1,1,'Other first chapter'),($1,4,'Other fourth chapter')",
    )
    .bind(other_novel)
    .execute(&pool)
    .await
    .unwrap();

    let chapter_repo = ChapterPgRepository::new(pool.clone());
    for (scope, expected) in [
        (novel, [(1, sources[0]), (3, sources[2])]),
        (
            other_novel,
            [(1, "Other first chapter"), (4, "Other fourth chapter")],
        ),
    ] {
        let mut chapters = chapter_repo
            .find_by_numbers(scope, &[4, 3, 1])
            .await
            .unwrap();
        chapters.sort_unstable_by_key(|chapter| chapter.chapter_number);
        assert_eq!(chapters.len(), expected.len());
        for (chapter, (number, source)) in chapters.iter().zip(expected) {
            assert_eq!(chapter.novel_id, scope);
            assert_eq!(chapter.chapter_number, number);
            assert_eq!(chapter.content, source);
        }
    }
    assert!(chapter_repo
        .find_by_numbers(novel, &[])
        .await
        .unwrap()
        .is_empty());

    let alice = Uuid::new_v4();
    let bob = Uuid::new_v4();
    let cora = Uuid::new_v4();
    let unproven = Uuid::new_v4();
    for (id, name, first) in [
        (alice, "Alice", 1),
        (bob, "Bob", 1),
        (cora, "Cora", 3),
        (unproven, "Shadow", 1),
    ] {
        sqlx::query("INSERT INTO characters (id,novel_id,name,role,first_appearance_chapter,description) VALUES ($1,$2,$3,'supporting',$4,'private future persona')")
            .bind(id).bind(novel).bind(name).bind(first).execute(&pool).await.unwrap();
    }
    let quoted = |chapters: &[i32]| json!({"confidence":1.0,"provenance":chapters.iter().map(|number| json!({"chapter_number":number,"excerpt":sources[*number as usize - 1]})).collect::<Vec<_>>()});
    let content = json!({
        "arcs":[], "events":[], "locations":[], "factions":[], "world_rules":[],
        "character_goals":[], "deaths":[], "unresolved_threads":[],
        "relationships":[
            {"id":"colleagues","from_character_id":alice,"to_character_id":bob,"kind":"colleagues","description":"They founded the library.","evidence":quoted(&[1])},
            {"id":"mixed","from_character_id":alice,"to_character_id":bob,"kind":"former colleagues","description":"Their alliance ended.","evidence":quoted(&[1,3])},
            {"id":"later","from_character_id":cora,"to_character_id":alice,"kind":"acquaintances","description":"Cora met Alice.","evidence":quoted(&[3])},
            {"id":"unproven","from_character_id":alice,"to_character_id":unproven,"kind":"visitors","description":"The caretaker answered.","evidence":quoted(&[1])}
        ],
        "ending":{"summary":"private future ending","character_states":{},"faction_states":{},"location_states":{},"unresolved_thread_ids":[],"evidence":quoted(&[3])}
    });
    for version in [1, 2] {
        let mut facts = content.clone();
        if version == 2 {
            facts["relationships"][0]["description"] = json!("unselected newer model");
        }
        sqlx::query("INSERT INTO canon_story_models (id,novel_id,model_version,schema_version,prompt_version,content) VALUES ($1,$2,$3,1,'canon-extraction-v1',$4)")
            .bind(Uuid::new_v4()).bind(novel).bind(version).bind(facts).execute(&pool).await.unwrap();
    }
    let legacy_id = Uuid::new_v4();
    sqlx::query("INSERT INTO character_relationships (id,novel_id,from_character_id,to_character_id,relationship_type,strength) VALUES ($1,$2,$3,$4,'whole-book relationship',88)")
        .bind(legacy_id).bind(novel).bind(alice).bind(bob).execute(&pool).await.unwrap();
    let app = router(http_state::state_with_pool(pool.clone()));
    let path = format!("/novels/{novel}/relationships/source-v1");
    for (principal, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(outsider), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(
            request(&app, "GET", &path, principal, false, None).await.0,
            expected
        );
    }
    let partial = request(&app, "GET", &path, Some(reader), false, None).await;
    assert_eq!(partial.0, StatusCode::OK);
    assert_eq!(partial.1["model_version"], 1);
    assert_eq!(partial.1["checkpoint_chapter"], 1);
    assert_eq!(partial.1["relationships"].as_array().unwrap().len(), 1);
    assert_eq!(partial.1["relationships"][0]["id"], "colleagues");
    assert_eq!(
        partial.1["relationships"][0]["source_citations"][0]["excerpt"],
        sources[0]
    );
    let serialized = partial.1.to_string();
    for hidden in [
        "Cora",
        "Shadow",
        "alliance ended",
        "private future",
        "unselected newer",
        "whole-book relationship",
        "strength",
        "confidence",
    ] {
        assert!(
            !serialized.contains(hidden),
            "unexpected source graph field: {hidden}"
        );
    }
    let alice_detail_path = format!("/characters/{alice}?chapter_chat=true");
    for bad_query in [
        format!("/characters/{alice}?chapter_chat=invalid"),
        format!("/novels/{novel}/characters?chapter_chat=invalid"),
    ] {
        assert_eq!(
            request(&app, "GET", &bad_query, Some(reader), false, None)
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let alice_detail = request(&app, "GET", &alice_detail_path, Some(reader), false, None).await;
    assert_eq!(alice_detail.0, StatusCode::OK);
    assert_eq!(
        alice_detail.1,
        json!({
            "id": alice, "novel_id": novel, "name": "Alice", "first_appearance_chapter": 1,
            "chapter_chat_through": 1,
            "chapter_chat_v1": {"through_chapter": 1, "source_chapter": 1, "excerpt": sources[0]},
        })
    );
    let legacy_shape =
        json!({"id": alice, "novel_id": novel, "name": "Alice", "first_appearance_chapter": 1});
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/characters/{alice}"),
            Some(reader),
            false,
            None
        )
        .await
        .1,
        legacy_shape
    );
    let legacy_list = request(
        &app,
        "GET",
        &format!("/novels/{novel}/characters"),
        Some(reader),
        false,
        None,
    )
    .await
    .1;
    assert!(legacy_list.as_array().unwrap().contains(&legacy_shape));
    assert!(legacy_list
        .as_array()
        .unwrap()
        .iter()
        .all(|character| character.as_object().unwrap().len() == 4));
    let partial_list = request(
        &app,
        "GET",
        &format!("/novels/{novel}/characters?chapter_chat=true"),
        Some(reader),
        false,
        None,
    )
    .await
    .1;
    assert_eq!(partial_list.as_array().unwrap().len(), 2);
    for character in partial_list.as_array().unwrap() {
        assert_eq!(character["chapter_chat_through"], 1);
        assert!(character.get("chapter_chat_v1").is_none());
    }
    for (character, principal) in [(alice, outsider), (cora, reader), (unproven, reader)] {
        assert_eq!(
            request(
                &app,
                "GET",
                &format!("/characters/{character}"),
                Some(principal),
                false,
                None
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    let progress_repo = PgReadingProgressRepository::new(pool.clone());
    progress_repo
        .set_identity(reader, novel, "character", Some("Bob"), Some(bob))
        .await
        .unwrap();
    let adopted_detail = request(&app, "GET", &alice_detail_path, Some(reader), false, None).await;
    assert_eq!(adopted_detail.0, StatusCode::OK);
    assert!(adopted_detail.1.get("chapter_chat_v1").is_none());
    assert!(adopted_detail.1.get("chapter_chat_through").is_none());
    progress_repo
        .set_identity(reader, novel, "self", None, None)
        .await
        .unwrap();
    let legacy = format!("/novels/{novel}/relationships");
    assert_eq!(
        request(&app, "GET", &legacy, Some(reader), false, None)
            .await
            .1,
        json!([])
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &format!("/progress/{novel}/advance"),
            Some(owner),
            false,
            Some(json!({"current_chapter":3}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let completed = request(&app, "GET", &path, Some(owner), false, None).await;
    assert_eq!(completed.0, StatusCode::OK);
    assert_eq!(completed.1["checkpoint_chapter"], 3);
    assert_eq!(completed.1["relationships"].as_array().unwrap().len(), 3);
    let full_detail = request(&app, "GET", &alice_detail_path, Some(owner), false, None).await;
    assert_eq!(full_detail.0, StatusCode::OK);
    assert_eq!(full_detail.1["persona_source_chapter_high_water"], 3);
    assert_eq!(
        full_detail.1["world_summary"],
        "private future world summary"
    );
    assert!(full_detail.1.get("chapter_chat_v1").is_none());
    let full_legacy = request(&app, "GET", &legacy, Some(owner), false, None).await;
    assert_eq!(full_legacy.1[0]["id"], legacy_id.to_string());
    assert_eq!(full_legacy.1[0]["strength"], 88);
    assert_eq!(
        request(&app, "GET", &path, Some(reader), false, None)
            .await
            .1,
        partial.1
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            &format!("/progress/{novel}"),
            Some(owner),
            false,
            Some(json!({"current_chapter":1}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, "GET", &path, Some(owner), false, None)
            .await
            .1,
        partial.1
    );
    sqlx::query("DELETE FROM novels WHERE id=$1 OR id=$2")
        .bind(novel)
        .bind(other_novel)
        .execute(&pool)
        .await
        .unwrap();
    for user in [owner, reader, outsider] {
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
    pool.close().await;
}

#[tokio::test]
#[ignore = "requires explicitly disposable TEST_DATABASE_URL; run with --ignored"]
async fn next_source_routes_pin_canon_and_never_rewind_progress_or_expose_future_authority() {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&std::env::var("TEST_DATABASE_URL").expect("provide disposable PostgreSQL"))
        .await
        .unwrap();
    let owner = Uuid::new_v4();
    let reader = Uuid::new_v4();
    let outsider = Uuid::new_v4();
    for user in [owner, reader, outsider] {
        sqlx::query("INSERT INTO users (id,email,password_hash) VALUES ($1,$2,'synthetic')")
            .bind(user)
            .bind(format!("source-http-{user}@test.invalid"))
            .execute(&pool)
            .await
            .unwrap();
    }
    let novel = Uuid::new_v4();
    sqlx::query("INSERT INTO novels (id,user_id,title,total_chapters,status) VALUES ($1,$2,'Synthetic source',10,'ready'::novel_status)").bind(novel).bind(owner).execute(&pool).await.unwrap();
    for user in [owner, reader] {
        sqlx::query("INSERT INTO user_novels (user_id,novel_id) VALUES ($1,$2)")
            .bind(user)
            .bind(novel)
            .execute(&pool)
            .await
            .unwrap();
    }
    for chapter in (1..=10).filter(|chapter| *chapter != 8) {
        sqlx::query("INSERT INTO chapters (novel_id,chapter_number,content) VALUES ($1,$2,'守门人走进城门。')").bind(novel).bind(chapter).execute(&pool).await.unwrap();
    }
    let character = Uuid::new_v4();
    let unproven = Uuid::new_v4();
    for (id, name) in [(character, "守门人"), (unproven, "未出现者")] {
        sqlx::query("INSERT INTO characters (id,novel_id,name,role,first_appearance_chapter) VALUES ($1,$2,$3,'supporting',1)").bind(id).bind(novel).bind(name).execute(&pool).await.unwrap();
    }
    let content = json!({
        "arcs":[], "locations":[{"id":"gate","name":"城门","description":"synthetic","evidence":evidence(&[1])}],
        "factions":[], "world_rules":[], "relationships":[],
        "events":[
            {"id":"next","sequence":2,"summary":"chapter two scene","caused_by":[],"location_ids":["gate"],"character_ids":[character],"faction_ids":[],"evidence":evidence(&[2])},
            {"id":"mixed","sequence":3,"summary":"whole future text","caused_by":[],"location_ids":[],"character_ids":[character],"faction_ids":[],"evidence":evidence(&[2,10])},
            {"id":"death-gated","sequence":4,"summary":"attached future death","caused_by":[],"location_ids":[],"character_ids":[character],"faction_ids":[],"evidence":evidence(&[2])},
            {"id":"unproven","sequence":5,"summary":"unproven name event","caused_by":[],"location_ids":[],"character_ids":[unproven],"faction_ids":[],"evidence":evidence(&[2])}
        ],
        "deaths":[{"id":"death","character_id":character,"event_id":"death-gated","description":"future death","evidence":evidence(&[2,10])}],
        "character_goals":[{"id":"goal","character_id":character,"description":"future goal","evidence":evidence(&[2,10])}],
        "unresolved_threads":[{"id":"thread","description":"future thread","evidence":evidence(&[2,10])}],
        "ending":{"summary":"ending","character_states":{},"faction_states":{},"location_states":{},"unresolved_thread_ids":[],"evidence":evidence(&[10])}
    });
    for version in [1, 2] {
        let mut version_content = content.clone();
        if version == 2 {
            version_content["events"][0]["summary"] =
                json!("newer model must not replace pinned scene");
        }
        sqlx::query("INSERT INTO canon_story_models (id,novel_id,model_version,schema_version,prompt_version,content) VALUES ($1,$2,$3,1,'canon-extraction-v1',$4)").bind(Uuid::new_v4()).bind(novel).bind(version).bind(version_content).execute(&pool).await.unwrap();
    }
    let app = router(http_state::state_with_pool(pool.clone()));
    let read_only_pool = PgPoolOptions::new()
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only = on")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let saved_app = router(http_state::state_with_pool(read_only_pool));
    let saved = format!("/progress/{novel}/saved");
    assert_eq!(
        request(&saved_app, "GET", &saved, None, false, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let absent = request(&saved_app, "GET", &saved, Some(reader), false, None).await;
    assert_eq!(absent.0, StatusCode::NOT_FOUND);
    assert_eq!(
        request(&saved_app, "GET", &saved, Some(outsider), false, None).await,
        absent
    );
    let progress_repo = PgReadingProgressRepository::new(pool.clone());
    assert!(progress_repo.get(reader, novel).await.unwrap().is_none());

    let progress = format!("/progress/{novel}");
    let initialized = request(&app, "GET", &progress, Some(reader), false, None).await;
    assert_eq!(initialized.0, StatusCode::OK);
    assert_eq!(initialized.1["current_chapter"], 1);
    assert_eq!(
        request(&saved_app, "GET", &saved, Some(reader), false, None).await,
        initialized
    );

    let advance = format!("/progress/{novel}/advance");
    assert_eq!(
        request(
            &app,
            "POST",
            &advance,
            None,
            false,
            Some(json!({"current_chapter":2}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &advance,
            Some(outsider),
            false,
            Some(json!({"current_chapter":2}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &advance,
            Some(reader),
            false,
            Some(json!({"current_chapter":2,"extra":true}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &advance,
            Some(reader),
            false,
            Some(json!({"current_chapter":11}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        request(
            &app,
            "POST",
            &advance,
            Some(reader),
            false,
            Some(json!({"current_chapter":8}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let first = request(
        &app,
        "POST",
        &advance,
        Some(reader),
        false,
        Some(json!({"current_chapter":3})),
    )
    .await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(first.1["current_chapter"], 3);
    let baseline_last_read_at: String = sqlx::query_scalar(
        "SELECT last_read_at::text FROM reading_progress WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(reader)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();

    assert_eq!(
        request(&saved_app, "GET", &saved, Some(reader), false, None).await,
        first
    );
    assert!(progress_repo
        .advance_chapter(reader, novel, 4, Some(3))
        .await
        .unwrap());
    let advanced: i32 = sqlx::query_scalar(
        "SELECT current_chapter FROM reading_progress WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(reader)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(advanced, 4);
    assert!(!progress_repo
        .advance_chapter(reader, novel, 5, Some(3))
        .await
        .unwrap());
    let stale_snapshot: i32 = sqlx::query_scalar(
        "SELECT current_chapter FROM reading_progress WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(reader)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stale_snapshot, 4);
    let before_rejection = request(
        &app,
        "GET",
        &format!("/progress/{novel}"),
        Some(reader),
        false,
        None,
    )
    .await
    .1;
    let guarded_rejection = request(
        &app,
        "POST",
        &advance,
        Some(reader),
        false,
        Some(json!({"current_chapter":5,"expected_current_chapter":3})),
    )
    .await;
    assert_eq!(guarded_rejection.0, StatusCode::CONFLICT);
    assert_eq!(
        guarded_rejection.1["error"]["code"],
        "reading_progress_changed"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/progress/{novel}"),
            Some(reader),
            false,
            None
        )
        .await
        .1,
        before_rejection
    );

    sqlx::query("UPDATE reading_progress SET reader_identity='守门人', reader_identity_type='character'::identity_type, reader_character_id=$3 WHERE user_id=$1 AND novel_id=$2")
        .bind(reader)
        .bind(novel)
        .bind(character)
        .execute(&pool)
        .await
        .unwrap();
    assert!(!progress_repo
        .advance_chapter(reader, novel, 5, Some(4))
        .await
        .unwrap());
    let identity_guard: (i32, String) = sqlx::query_as(
        "SELECT current_chapter, reader_identity_type::text FROM reading_progress WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(reader)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(identity_guard, (4, "character".into()));
    let character_before = request(
        &app,
        "GET",
        &format!("/progress/{novel}"),
        Some(reader),
        false,
        None,
    )
    .await
    .1;
    let character_rejection = request(
        &app,
        "POST",
        &advance,
        Some(reader),
        false,
        Some(json!({"current_chapter":5,"expected_current_chapter":4})),
    )
    .await;
    assert_eq!(character_rejection.0, StatusCode::CONFLICT);
    assert_eq!(
        character_rejection.1["error"]["code"],
        "reading_progress_changed"
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("/progress/{novel}"),
            Some(reader),
            false,
            None
        )
        .await
        .1,
        character_before
    );
    sqlx::query("UPDATE reading_progress SET reader_identity=NULL, reader_identity_type='self'::identity_type, reader_character_id=NULL WHERE user_id=$1 AND novel_id=$2")
        .bind(reader)
        .bind(novel)
        .execute(&pool)
        .await
        .unwrap();

    let mut race = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM reading_progress WHERE user_id=$1 AND novel_id=$2 FOR UPDATE")
        .bind(reader)
        .bind(novel)
        .fetch_one(&mut *race)
        .await
        .unwrap();
    let racing_repo = PgReadingProgressRepository::new(pool.clone());
    let admission =
        tokio::spawn(async move { racing_repo.advance_chapter(reader, novel, 5, Some(4)).await });
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_stat_activity WHERE datname = current_database() AND wait_event_type = 'Lock' AND query LIKE 'UPDATE reading_progress SET current_chapter%')",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("guarded progress update should wait on the locked row");
    sqlx::query("UPDATE reading_progress SET current_chapter=2 WHERE user_id=$1 AND novel_id=$2")
        .bind(reader)
        .bind(novel)
        .execute(&mut *race)
        .await
        .unwrap();
    race.commit().await.unwrap();
    assert!(!admission.await.unwrap().unwrap());
    let raced_rewind: i32 = sqlx::query_scalar(
        "SELECT current_chapter FROM reading_progress WHERE user_id=$1 AND novel_id=$2",
    )
    .bind(reader)
    .bind(novel)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(raced_rewind, 2);
    sqlx::query("UPDATE reading_progress SET current_chapter=3, last_read_at=$3::timestamptz, reader_identity=NULL, reader_identity_type='self'::identity_type, reader_character_id=NULL WHERE user_id=$1 AND novel_id=$2")
        .bind(reader)
        .bind(novel)
        .bind(baseline_last_read_at)
        .execute(&pool)
        .await
        .unwrap();

    sqlx::query("UPDATE reading_progress SET reader_identity='自选名字', deviation_mode='remix' WHERE user_id=$1 AND novel_id=$2").bind(reader).bind(novel).execute(&pool).await.unwrap();
    let identity = request(
        &app,
        "GET",
        &format!("/progress/{novel}"),
        Some(reader),
        false,
        None,
    )
    .await
    .1;
    let stale = request(
        &app,
        "POST",
        &advance,
        Some(reader),
        false,
        Some(json!({"current_chapter":2})),
    )
    .await;
    assert_eq!(stale.0, StatusCode::OK);
    assert_eq!(stale.1["current_chapter"], 3);
    for field in [
        "id",
        "reader_identity",
        "reader_identity_type",
        "reader_character_id",
        "deviation_mode",
        "created_at",
    ] {
        assert_eq!(stale.1[field], identity[field]);
    }
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM reading_progress WHERE user_id=$1 AND novel_id=$2 FOR UPDATE")
        .bind(reader)
        .bind(novel)
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    let started = std::time::Instant::now();
    let blocked = PgReadingProgressRepository::new(pool.clone())
        .advance_chapter(reader, novel, 6, None)
        .await;
    let error = blocked.unwrap_err();
    assert!(error
        .downcast_ref::<sqlx::Error>()
        .and_then(sqlx::Error::as_database_error)
        .is_some_and(|error| error.code().is_some_and(|code| code == "55P03")));
    assert!(started.elapsed() < std::time::Duration::from_secs(6));
    blocker.rollback().await.unwrap();
    let after_block = request(
        &app,
        "GET",
        &format!("/progress/{novel}"),
        Some(reader),
        false,
        None,
    )
    .await;
    assert_eq!(after_block.1["current_chapter"], 3);
    let (a, b) = tokio::join!(
        request(
            &app,
            "POST",
            &advance,
            Some(reader),
            false,
            Some(json!({"current_chapter":4}))
        ),
        request(
            &app,
            "POST",
            &advance,
            Some(reader),
            false,
            Some(json!({"current_chapter":5}))
        ),
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    let raced = request(
        &app,
        "GET",
        &format!("/progress/{novel}"),
        Some(reader),
        false,
        None,
    )
    .await;
    assert_eq!(raced.1["current_chapter"], 5);
    let url = format!("/internal/novels/{novel}/world-entry/1?source_extension=true&model_version=1&from_source_chapter=1&target_chapter=2");
    assert_eq!(
        request(&app, "GET", &url, Some(reader), false, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let delta = request(&app, "GET", &url, Some(reader), true, None).await;
    assert_eq!(delta.0, StatusCode::OK);
    assert_eq!(delta.1["model_version"], 1);
    assert_eq!(delta.1["scheduled_events"].as_array().unwrap().len(), 1);
    assert_eq!(
        delta.1["scheduled_events"][0]["definition"]["summary"],
        "chapter two scene"
    );
    assert_eq!(
        delta.1["scheduled_events"][0]["source_chapters"],
        json!([1, 2])
    );
    assert_eq!(delta.1["characters"].as_array().unwrap().len(), 1);
    assert!(delta.1["character_goals"].as_array().unwrap().is_empty());
    assert!(delta.1["threads"].as_array().unwrap().is_empty());
    assert!(delta.1.get("series_setting").is_none());
    assert!(delta.1.get("dead_character_ids").is_none());
    assert_eq!(
        request(
            &app,
            "GET",
            &url.replace("model_version=1", "model_version=99"),
            Some(reader),
            true,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &url.replace("&model_version=1", ""),
            Some(reader),
            true,
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // The absolute PUT intentionally retains rewind semantics; the source read then fails closed.
    assert_eq!(
        request(
            &app,
            "PUT",
            &format!("/progress/{novel}"),
            Some(reader),
            false,
            Some(json!({"current_chapter":1}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, "GET", &url, Some(reader), true, None).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    request(
        &app,
        "POST",
        &advance,
        Some(reader),
        false,
        Some(json!({"current_chapter":10})),
    )
    .await;
    let late = request(
        &app,
        "GET",
        &url.replace(
            "from_source_chapter=1&target_chapter=2",
            "from_source_chapter=9&target_chapter=10",
        ),
        Some(reader),
        true,
        None,
    )
    .await;
    assert_eq!(late.0, StatusCode::OK);
    let events = late.1["scheduled_events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[1]["definition"]["source_chapters"], json!([2, 10]));
    assert_eq!(
        events[2]["definition"]["death_character_ids"],
        json!([character])
    );
    let legacy = request(
        &app,
        "GET",
        &format!("/internal/novels/{novel}/world-entry/1"),
        Some(reader),
        true,
        None,
    )
    .await;
    assert_eq!(legacy.0, StatusCode::OK);
    assert_eq!(legacy.1["model_version"], 2);
    assert!(legacy.1.get("unlocked_through_chapter").is_some());
    assert!(legacy.1.get("from_source_chapter").is_none());
    // Remove only this fixture's exact identities and source data.
    sqlx::query("DELETE FROM novels WHERE id=$1")
        .bind(novel)
        .execute(&pool)
        .await
        .unwrap();
    for user in [owner, reader, outsider] {
        sqlx::query("DELETE FROM users WHERE id=$1")
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
    }
}
