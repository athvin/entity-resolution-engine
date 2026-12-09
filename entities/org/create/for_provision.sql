INSERT INTO public.orgs (id, name, config_path, env, drop_root, state)
VALUES ($id, $name, $config_path, $env, $drop_root, 'provisioning')
ON CONFLICT (name) DO NOTHING
