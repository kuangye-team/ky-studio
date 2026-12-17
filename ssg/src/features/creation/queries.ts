import { useQuery } from '@tanstack/react-query'
import { resource, queryError } from '../../shared/api/query'
import type { Instance } from '../instances/types'
import type { Mode, Workflow, WorkflowMenu } from './types'
import { expandMenu } from './workflowSelection'

export function useWorkflows(mode?: Mode) {
  const query = useQuery({
    ...resource<WorkflowMenu[]>(['workflow-menu', mode], '/workflows?mode=' + mode),
    enabled: !!mode, select: expandMenu, staleTime: Infinity, gcTime: 60_000,
  })
  return {
    workflows: query.data ?? [], error: queryError(query.error),
    ready: !!mode && !query.isPending, reload: () => { if (mode) void query.refetch() },
  }
}

export function workflowDetail(instance?: Instance, id?: string) {
  const params = new URLSearchParams({ ...(instance ? { instance_id: instance.id } : { scene: 'standard' }), workflow_id: id ?? '' })
  return {
    ...resource<Workflow>(['model-files', instance?.id, 'detail', instance?.scene, instance?.file_paths, id],
      '/workflows/detail?' + params),
    staleTime: 60_000, gcTime: 60_000,
  }
}

export function useWorkflowDetail(instance?: Instance, id?: string) {
  return useQuery({
    ...workflowDetail(instance, id), enabled: !!id,
    // Automatic reference matching may switch recipes in the middle of typing.
    placeholderData: previous => id ? previous : undefined,
  })
}
