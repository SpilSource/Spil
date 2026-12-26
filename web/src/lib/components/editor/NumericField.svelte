<script lang="ts">
  let {
    label,
    value,
    min,
    max,
    step = 'any',
    required = true,
    change,
  }: {
    label: string;
    value: number | undefined;
    min?: number | undefined;
    max?: number | undefined;
    step?: number | 'any';
    required?: boolean;
    change: (next: number | undefined) => void;
  } = $props();
</script>

<label>
  {label}
  <input
    type="number"
    {min}
    {max}
    {step}
    {required}
    value={value ?? ''}
    oninput={({ currentTarget }) => {
      if (!currentTarget.validity.valid) return;
      if (!required && !currentTarget.value) change(undefined);
      else if (Number.isFinite(currentTarget.valueAsNumber)) change(currentTarget.valueAsNumber);
    }}
    onblur={({ currentTarget }) => {
      currentTarget.value = String(value ?? '');
    }}
  />
</label>

<style>
  label {
    min-width: 0;
    flex: 1 1 6rem;
  }
  input:invalid {
    border-color: light-dark(var(--failure), var(--danger));
  }
</style>
