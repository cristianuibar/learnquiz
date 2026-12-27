INSERT INTO user(id,name,email,email_verified,is_anonymous,banned,created_at,updated_at)
VALUES ('old-user','Ana','Ana@example.com',1,NULL,NULL,1700000000000,1700000000010);
INSERT INTO account(id,account_id,provider_id,user_id,password,created_at,updated_at)
VALUES ('old-account','old-user','credential','old-user','legacy-hash',1700000000000,1700000000010);
INSERT INTO session(id,user_id,token,expires_at,created_at,updated_at)
VALUES ('old-session','old-user','old-token',2100000000000,1700000000000,1700000000010);
INSERT INTO verification(id,identifier,value,expires_at,created_at,updated_at)
VALUES ('old-verification','Ana@example.com','legacy-code',2100000000000,1700000000000,1700000000010);

INSERT INTO organization(id,name,slug,metadata,created_at)
VALUES ('co','Lab','lab','{"region":"EU"}',1700000000000);
INSERT INTO member(id,organization_id,user_id,role,created_at)
VALUES ('member-1','co','old-user','owner',1700000000000);
INSERT INTO job_roles(id,org_id,name,created_at) VALUES ('tech','co','Technician',1700000000000);
INSERT INTO member_role_assignments(user_id,org_id,job_role_id,assigned_at)
VALUES ('old-user','co','tech',1700000000000);
INSERT INTO invitation(id,organization_id,email,expires_at,created_at,inviter_id,job_role_id,invitee_name)
VALUES ('invite','co','jo@example.com',2100000000000,1700000000000,'old-user','tech','Jo');
INSERT INTO consents(user_id,kind,accepted_at) VALUES ('old-user','disclosure-v1',1700000000010);
INSERT INTO org_settings(org_id,company_name,working_hours_json,logo_key)
VALUES ('co','Lab','{"days":[1,2,3,4,5],"start":"09:00","end":"17:00"}','logos/co.png');

INSERT INTO topics(id,org_id,job_role_id,title,status,created_at)
VALUES ('safety','co','tech','Safety','ready',1700000000000);
INSERT INTO sources(id,topic_id,title,kind,r2_key,body_text,version,uploaded_by,created_at)
VALUES ('doc','safety','Manual','pdf','documents/co/manual.pdf','Press red to stop.',2,'old-user',1700000000000);
INSERT INTO units(id,topic_id,"order",name) VALUES ('controls','safety',0,'Controls');
INSERT INTO concepts(id,topic_id,unit_id,"order",name,summary,source_id,grounded)
VALUES ('stop','safety','controls',0,'Stop','Emergency stop','doc',1),
       ('reset','safety','controls',1,'Reset','Restart safely','doc',1);
INSERT INTO concept_edges(topic_id,from_id,to_id) VALUES ('safety','stop','reset');
INSERT INTO items(id,concept_id,topic_id,source_id,source_version,format,generated_by,payload_json,created_at)
VALUES ('button','stop','safety','doc',2,'mcq','model-a',
    '{"format":"mcq","stem":"Which button stops the machine?","options":[
    {"id":"a","text":"Red","is_correct":true,"feedback":"Stops"},
    {"id":"b","text":"Blue","is_correct":false,"feedback":"Resets"}],
    "explanation":"Use the red button","difficulty":3,"grounded":true}',1700000000000);
INSERT INTO model_calls(id,learner_id,topic_id,org_id,purpose,model,latency_ms,ok,created_at)
VALUES ('call','old-user','safety','co','items','model-a',120,1,1700000000000);

INSERT INTO sessions(id,learner_id,topic_id,kind,item_ids_json,started_at,ended_at,correct_count,xp)
VALUES ('play','old-user','safety','session','["button"]',1700000001000,1700000003000,1,10);
INSERT INTO attempts(id,learner_id,session_id,item_id,concept_id,at,answer_json,correct,score,confidence,
    response_ms,rating,p_known_before,p_known_after)
VALUES ('attempt','old-user','play','button','stop',1700000002123,'{"optionId":"a"}',1,1,'sure',1123,3,0.3,0.72);
INSERT INTO item_flags(id,item_id,user_id,reason,attempt_id,created_at,resolved_at)
VALUES ('flag','button','old-user','unclear','attempt',1700000004000,1700000005000);
INSERT INTO placements(id,learner_id,topic_id,log_json,level_result,created_at)
VALUES ('placement','old-user','safety','[]',3,1700000001000);
INSERT INTO learner_topic(learner_id,topic_id,last_session_at,xp) VALUES ('old-user','safety',1700000003000,10);
INSERT INTO learner_unit(learner_id,unit_id,unlocked_at) VALUES ('old-user','controls',1700000001000);
INSERT INTO learner_concept(learner_id,concept_id,p_known,n_attempts,updated_at)
VALUES ('old-user','stop',0.72,1,1700000002123);
INSERT INTO learner_item(learner_id,item_id,due,stability,difficulty,state,reps,last_review,scheduled_days)
VALUES ('old-user','button',1700259202123,3.2,5.25,2,1,1700000002123,3);
INSERT INTO badges(learner_id,badge,earned_at) VALUES ('old-user','first',1700000003000);

INSERT INTO push_subscriptions(id,user_id,endpoint,p256dh,auth,release_hash,created_at)
VALUES ('device','old-user','ExpoPushToken[abc]','','','release-hash',1700000001000);
INSERT INTO push_log(id,user_id,subscription_id,outcome,item_id,session_id,created_at)
VALUES ('sent','old-user','device','accepted','button','play',1700000001000);
INSERT INTO push_prefs(user_id,enabled,timezone,days_json,updated_at)
VALUES ('old-user',1,'Europe/Bucharest','[1,2,3]',1700000001000);
INSERT INTO push_revocations(hash,revoked_at) VALUES ('previous-hash',1700000001000);

INSERT INTO model_calls(id,learner_id,topic_id,purpose,model,latency_ms,prompt_tokens,cost_usd,ok,created_at)
VALUES ('capped','old-user','removed-topic','curriculum','model-a',240,123,0.015,0,1700000000000);
