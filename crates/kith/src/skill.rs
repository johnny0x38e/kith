use kith_client::{HttpSseTransport, SkillToggleState};
use kith_protocol::ids::ProjectId;
use std::io::Write;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillAction {
    List { project: Option<ProjectId> },
    Enable { name: String, project: Option<ProjectId> },
    Disable { name: String, project: Option<ProjectId> },
    Reset { name: String, project: Option<ProjectId> },
}

fn print<W: Write>(skills: &[SkillToggleState], out: &mut W) -> anyhow::Result<()> {
    for skill in skills {
        writeln!(
            out,
            "{}\tglobal={}\tproject={}\teffective={}\t{}",
            skill.skill.name,
            skill.global.map_or("-", |v| if v { "on" } else { "off" }),
            skill.project.map_or("-", |v| if v { "on" } else { "off" }),
            if skill.effective { "on" } else { "off" },
            skill.skill.description
        )?;
    }
    Ok(())
}

pub async fn execute_skill<W: Write>(
    client: &HttpSseTransport,
    action: SkillAction,
    out: &mut W,
) -> anyhow::Result<()> {
    let skills = match action {
        SkillAction::List { project } => client.list_skills(project.as_ref()).await?,
        SkillAction::Enable { name, project: None } => client.set_skill_global(&name, Some(true)).await?,
        SkillAction::Disable { name, project: None } => client.set_skill_global(&name, Some(false)).await?,
        SkillAction::Reset { name, project: None } => client.set_skill_global(&name, None).await?,
        SkillAction::Enable { name, project: Some(project) } => {
            client.set_project_skill(&project, &name, Some(true)).await?
        }
        SkillAction::Disable { name, project: Some(project) } => {
            client.set_project_skill(&project, &name, Some(false)).await?
        }
        SkillAction::Reset { name, project: Some(project) } => client.set_project_skill(&project, &name, None).await?,
    };
    print(&skills, out)
}
