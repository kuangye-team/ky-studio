import { useQueries, useQuery, useQueryClient } from '@tanstack/react-query'
import { api, post } from '../../shared/api/client'
import { loaderSetting } from './loader'
import type { Instance } from '../instances/types'
import type { Workflow } from '../creation/types'
import type { WorkflowFileChoice } from './types'
import { preferredWorkflowId, type FileCheck } from './files'
import { resource, queryError } from '../../shared/api/query'
import { instanceKey } from '../instances/keys'

const checkScope = (instance: Instance, id: string) => ['file-check', ...instanceKey(instance), id]

function workflowFiles(instance?: Instance, workflowId?: string) {
  const url = instance && workflowId
    ? '/instances/' + encodeURIComponent(instance.id) + '/model-files?workflow_id=' + encodeURIComponent(workflowId)
    : ''
  return resource<Workflow>(['model-files', ...instanceKey(instance), instance?.file_paths, workflowId], url)
}

export function useWorkflowFiles(instance?: Instance, workflowId?: string, enabled = true) {
  const client = useQueryClient()
  const query = useQuery({
    ...workflowFiles(instance, workflowId),
    enabled: !!instance && !!workflowId && enabled, staleTime: 30_000, gcTime: 60_000,
  })
  return {
    workflow: query.data, error: queryError(query.error), loading: query.isFetching,
    refresh: () => { if (instance && workflowId) void query.refetch() },
    async preferred() {
      if (!instance || !workflowId) return
      const current = await client.fetchQuery(workflowFiles(instance, workflowId))
      const id = preferredWorkflowId(current)
      // Switching weights can also change which encoders and decoders are needed.
      if (id !== current.id) return client.fetchQuery(workflowFiles(instance, id))
      // Older manual checks must not hide files that have since gone missing.
      const scope = checkScope(instance, id)
      await client.resetQueries({
        queryKey: scope,
        predicate: q => !current.optional_models.some(file => file.id === q.queryKey[scope.length]),
      })
      return current
    },
  }
}

type CheckResult = FileCheck & { message: string }

export function useFileChecks(instance: Instance, workflow: Workflow, files: WorkflowFileChoice[], paths: Record<string, string>) {
  const client = useQueryClient()
  const endpoint = '/instances/' + encodeURIComponent(instance.id) + '/model-files/check'
  const scope = checkScope(instance, workflow.id)
  function options(file: WorkflowFileChoice, path: string) {
    const body = { workflow_id: workflow.id, file_id: file.id, path: loaderSetting(file, path) }
    return {
      queryKey: [...scope, file.id, path], gcTime: 0,
      queryFn: ({ signal }: { signal: AbortSignal }) => api<CheckResult>(endpoint, { ...post(body), signal }),
    }
  }
  const queries = useQueries({
    queries: files.map(file => ({ ...options(file, paths[file.id] ?? ''), enabled: false })),
  })
  const checks = Object.fromEntries(files.map(({ id }, index) => {
    const query = queries[index]
    const result = query.error ? { exists: null, message: queryError(query.error) } : query.data
    return [id, { pending: query.isFetching, result }]
  }))
  return {
    checks,
    check: (file: WorkflowFileChoice, path: string) => client.prefetchQuery(options(file, path)),
    reset: () => client.resetQueries({ queryKey: scope }),
  }
}
