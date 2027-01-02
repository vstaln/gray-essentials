use serde_json::{Value, json};

const PROMPT: &str = r#"The user wants a swarm for this job: several subagents that share the work and do it at the same time.

<job>
{JOB}
</job>

1. Look at what the job touches before you split it. If it is too small to gain from several agents, say so in one sentence and do it yourself.
2. Split it into tasks and put them on the list with one call of subagent_tasks, action add. What others build on, such as a format or an interface, is a task of its own and comes first. In the details write what an agent that has not seen this chat needs: the goal, the files it may change, and how it can tell that its part works. Two tasks that change the same file must come one after the other, so put the title of the first in the after of the second.
3. Show the user the split as a table before anyone starts: number, task, files, and what it waits for. Say how many agents you start. Do not wait for an answer.
4. Start all the agents at once with subagent_spawn and its tasks, one for each task that can at some point be done beside others. Start those too whose first task is not ready yet: they ask the list, find nothing, and are woken when something is. Give each a short first name. Tell each the whole job in a few sentences, to work from the task list with subagent_tasks and do what its replies say, to change only the files of its own task, and to write to a teammate with subagent_message when something concerns them.
5. End your turn. Each report arrives as a message. While tasks are open, answer a report with at most one sentence and end your turn again. If a task is ready and nobody is at work, start another agent for it.
6. When every task is done, start one new subagent called checker. It must not have built any of this. Give it the job word for word and where the result is, but not what the others reported. Tell it to use the result the way the user would, to look for what is missing or wrong, to change nothing, and to report each problem with the steps that show it.
7. Put every real problem it finds on the list as a task and send it to the agent that built that part. When those are done, have another new checker look. If the same problem comes back a second time, stop and tell the user.
8. At the end tell the user what was made, what the checker tried, and what is left."#;

pub fn start(argv: &[Value]) -> Value {
    let words: Vec<&str> = argv.iter().filter_map(Value::as_str).collect();
    let job = words.join(" ");
    match job.trim() {
        "" => json!({"text": "Say what the swarm should do: /swarm <job>"}),
        job => json!({"prompt": PROMPT.replace("{JOB}", job)}),
    }
}
