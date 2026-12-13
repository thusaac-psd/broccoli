//! Opt-in workload. Timings are observations, never test assertions.
mod common;
use crate::common::{CPP_ORIGINAL, E2eTestApp};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::json;
use server::dispatcher::plugin_timer::{TimerConfig, tick_once};
use std::time::Instant;

fn program(mut seed: u32) -> String {
    // A minority cohort uses a complete distinct solution. This keeps the
    // reference eligible even after the common boilerplate is removed.
    if seed == 0 {
        let mut src = CPP_ORIGINAL.to_owned();
        let extra = 150usize.saturating_sub(src.lines().count());
        for i in 0..extra {
            src.push_str(&format!("int variable{i} = {i};\n"));
        }
        return src;
    }
    let statements = [
        "if(x>i) x -= i;",
        "x = x % 37 + i;",
        "if(x&1) ++i; else x >>= 1;",
        "a[i&31] += i;",
        "for(int j=0;j<4;++j) x+=a[j];",
        "x ^= (i+3) * 2;",
        "if(a[i%32]) x += a[i%32];",
        "x = i < x ? i : x;",
        "x += (x ^ i) & 15;",
        "i += x ? 1 : 2;",
        "while(x>100) x >>= 1;",
        "x = a[i&31] + a[x&31];",
    ];
    let mut src = String::from("int main(){\nint x=0, i=0, a[32]={};\n");
    for _ in 0..146 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        src.push_str(statements[(seed as usize >> 16) % statements.len()]);
        src.push('\n');
    }
    src.push_str("return x;\n}\n");
    src
}

async fn measure(n: i32) {
    let app = E2eTestApp::start(crate::common::stack().workers(Vec::new())).await;
    let admin = app
        .create_user_with_role("reviewer", "password", "admin")
        .await;
    let problem = app.create_problem(&admin, "Scale").await;
    let contest = app.create_contest(&admin, "Scale", true, false).await;
    app.add_problem_to_contest(contest, problem, &admin).await;
    let url = format!("/api/v1/p/dolos/api/plugins/dolos/contests/{contest}");
    let pool: Vec<_> = (0..1280).map(program).collect();
    app.db
        .execute_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                r#"INSERT INTO "user" (id,username,display_name,password)
           SELECT i+10000,'seat'||i,'Seat '||i,'unused' FROM generate_series(1,{n}) i"#
            ),
        ))
        .await
        .unwrap();
    let seed = format!(
        r#"
        WITH examples AS MATERIALIZED (SELECT v,idx FROM jsonb_array_elements_text($1::jsonb) WITH ORDINALITY AS a(v,idx))
        INSERT INTO submission(files,language,user_id,problem_id,contest_id,contest_type,status,verdict,score,created_at)
        SELECT jsonb_build_array(jsonb_build_object('filename','main.cpp','content',v)),
               'cpp', i+10000,{problem},{contest},'icpc','Judged',
               CASE WHEN attempt IN(1,20) THEN 'Accepted' ELSE 'WrongAnswer' END,
               CASE WHEN attempt=10 THEN 100 ELSE 10 END, now()+attempt*interval '1 second'
        FROM generate_series(1,{n}) i CROSS JOIN generate_series(1,20) attempt
        JOIN examples ON true WHERE idx=((i-1)%64)*20+attempt"#
    );
    app.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            seed,
            [json!(pool).into()],
        ))
        .await
        .unwrap();
    let body = json!({"references":[{
        "problem_id":problem, "language":"cpp", "label":"Synthetic", "source":program(0)
    }]});
    let refs = app
        .post_with_token(&format!("{url}/references"), &body, &admin)
        .await;
    assert_eq!(refs.status, 200, "{}", refs.text);
    let run = app
        .post_with_token(&format!("{url}/runs"), &json!({}), &admin)
        .await;
    assert_eq!(run.status, 200, "{}", run.text);
    let now = Instant::now();
    let mut longest = std::time::Duration::ZERO;
    for count in 1..=500 {
        let tick = Instant::now();
        let stats = tick_once(app.state(), &TimerConfig::default())
            .await
            .unwrap();
        longest = longest.max(tick.elapsed());
        let ov = app.get_with_token(&format!("{url}/overview"), &admin).await;
        assert_eq!(ov.status, 200, "{}", ov.text);
        let status = &ov.body["data"]["problems"][0];
        eprintln!(
            "SCALE {n} contestants tick={count} elapsed={:?} max_tick={longest:?} {stats:?} {status}",
            now.elapsed()
        );
        if status["pending"] == false
            && !matches!(
                status["reference_status"].as_str(),
                Some("queued" | "running")
            )
        {
            assert_eq!(status["reference_status"], "done", "{status}");
            assert_eq!(status["run_status"], "done");
            assert_eq!(status["submissions"], n);
            assert!(
                status["reference_flagged"].as_i64().unwrap() > 0,
                "{status}"
            );
            assert!(count > 2);
            return;
        }
    }
    panic!("check did not finish");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "contest-scale WASM benchmark"]
async fn scale_500() {
    measure(500).await;
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "contest-scale WASM benchmark"]
async fn scale_2000() {
    measure(2000).await;
}
