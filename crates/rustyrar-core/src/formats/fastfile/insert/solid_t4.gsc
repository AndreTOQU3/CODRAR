// MODEL: collision made by CODRAR. It follows every script_model that uses this model.

main()
{
//PRECACHE
	level thread codrar_watch();
}

codrar_watch()
{
	for ( ;; )
	{
		all = getentarray( "script_model", "classname" );

		for ( i = 0; i < all.size; i++ )
		{
			if ( isdefined( all[i].model ) && all[i].model == "MODEL" && !isdefined( all[i].codrar_solid ) )
			{
				all[i].codrar_solid = 1;
				level thread codrar_follow( all[i] );
			}
		}

		wait 0.5;
	}
}

codrar_follow( obj )
{
	boxes = [];
//BOXES
	origin = obj.origin;
	angles = obj.angles;
	codrar_put( boxes, origin, angles );

	while ( isdefined( obj ) && isdefined( obj.model ) && obj.model == "MODEL" )
	{
		if ( obj.origin != origin || obj.angles != angles )
		{
			// The boxes come back when the model stops.
			codrar_remove( boxes );

			while ( isdefined( obj ) && ( obj.origin != origin || obj.angles != angles ) )
			{
				origin = obj.origin;
				angles = obj.angles;
				wait 0.2;
			}

			if ( isdefined( obj ) )
				codrar_put( boxes, origin, angles );
		}

		wait 0.1;
	}

	codrar_remove( boxes );

	if ( isdefined( obj ) )
		obj.codrar_solid = undefined;
}

codrar_box( name, offset )
{
	box = spawnstruct();
	box.name = name;
	box.offset = offset;
	return box;
}

codrar_put( boxes, origin, angles )
{
	for ( i = 0; i < boxes.size; i++ )
	{
		if ( isdefined( boxes[i].stays ) )
			continue;

		boxes[i].clip = spawncollision( boxes[i].name, "collider", codrar_place( boxes[i].offset, origin, angles ), angles );

		if ( !isdefined( boxes[i].clip ) )
			boxes[i].stays = 1;
	}
}

codrar_remove( boxes )
{
	for ( i = 0; i < boxes.size; i++ )
	{
		if ( isdefined( boxes[i].clip ) )
			boxes[i].clip delete();
	}
}

codrar_place( offset, origin, angles )
{
	return origin + anglestoforward( angles ) * offset[0] - anglestoright( angles ) * offset[1] + anglestoup( angles ) * offset[2];
}
